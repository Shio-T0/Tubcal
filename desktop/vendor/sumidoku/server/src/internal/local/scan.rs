//! Scheduled full scan of a local instance (kmrs's scan_root_folder analogue): diffs the indexed manga
//! against the filesystem. A vanished, unprotected manga/chapter is trashed (soft delete) instead of
//! deleted; reappearance clears the flag in place. Indexing is scan-level cheap: title from the leaf
//! directory name and the chapter list from enumeration, initialized = 0 — archive-opening metadata and
//! page analysis belong to the post-scan analysis pass (`analyze.rs`) and to the on-open path.
//!
//! Safety invariants, pinned by tests:
//! - failed-directory protection: anything under an unreadable path is excluded from the trash diff;
//! - empty-scan guard: zero hits with any failed directory trashes nothing (we do not know the state);
//! - empty-root guard: a readable root with no visible entries (an unmounted mount point reads as an
//!   empty directory) and live rows underneath fails the scan as root_unavailable — a zero-key,
//!   zero-failure listing from such a root must never reach the trash diff;
//! - a mid-scan IO error fails the whole scan (the module contract: reconciling against half a listing
//!   would mistake unscanned chapters for deleted ones).

use crate::server_state::{self, LOCAL_LAST_SCAN_AT};
use crate::error::ApiResult;
use crate::model::unix_now;
use crate::source::reconcile_chapters_detailed;
use crate::state::AppState;
use crate::task::{PRIORITY_DERIVED, PRIORITY_MANUAL, PRIORITY_SCHEDULED};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const KIND_SCAN: &str = "local_scan";
pub const KIND_ANALYZE: &str = "local_analyze";

static SCAN_REQUEST_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Each trigger needs a distinct identity even when its visible settings are unchanged, so a newer request
/// cannot be mistaken for a duplicate during the terminal write.
fn next_scan_request_id() -> String {
	let nanos = std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.unwrap_or_default()
		.as_nanos();
	format!("{nanos}-{}", SCAN_REQUEST_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

#[derive(Debug, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanOutcome {
	pub scanned: i64,
	pub indexed: i64,
	pub unchanged: i64,
	pub reconciled: i64,
	pub trashed: i64,
	pub restored: i64,
	pub protected: i64,
	pub chapters_trashed: i64,
	pub chapters_restored: i64,
}

#[derive(sqlx::FromRow)]
struct PersistedManga {
	id: i64,
	key: String,
	trashed_at: Option<i64>,
	scan_mtime: Option<i64>,
	local_entry_kind: Option<String>,
}

/// Reads one discovered entry's chapters for the upsert pass. Discovery and this read are separate passes, so
/// an entry can vanish or turn unreadable in between (a library being reorganised): that entry is skipped with
/// a warning instead of failing the whole scan, and its row already stayed out of the trash pass by being listed
async fn scan_listed_entry(
	source_id: i64,
	roots: &[std::path::PathBuf],
	key: &str,
	exclusions: &[String],
) -> Option<super::ChapterScan> {
	let scanned = match super::resolve_key(roots, key) {
		Ok((dir, rel)) => super::scan_chapters(dir, rel, exclusions).await,
		Err(e) => Err(e),
	};
	scanned
		.inspect_err(|e| tracing::warn!(source_id, key, "local scan skipped an entry it could not read: {e:?}"))
		.ok()
}

/// A reconcile means the manga's subtree changed on disk: a chapter analysed to zero pages (an empty
/// directory, a broken archive) may hold pages now, so it becomes eligible for the analysis pass again
async fn clear_zero_page_stamps(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, manga_id: i64) -> ApiResult<()> {
	crate::store::chapter::clear_manga_analyzed(tx, manga_id).await?;
	Ok(())
}

/// kmrs's is_protected_url: an entry protects itself and everything below it; keyed forms already carry
/// their root prefix, and a sibling like seriesAB must not match seriesA
fn is_protected(key: &str, failed: &[String]) -> bool {
	failed
		.iter()
		.any(|entry| key == entry || key.starts_with(&format!("{entry}/")))
}

/// Whether the key's leaf name carries an archive extension: the shape test for a oneshot entry. Only the
/// filesystem shape decides a row's fate during reconcile — a directory named "Series.cbz" is a directory
fn is_archive_name(key: &str) -> bool {
	key.rsplit('/')
		.next()
		.unwrap_or(key)
		.rsplit('.')
		.next()
		.is_some_and(|ext| ["cbz", "zip", "epub"].iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

/// `Some(true)` when a root holds at least one entry the scan would count (not dot-prefixed, not
/// `@eaDir` — the skip rule `read_items` applies), `Some(false)` when it holds none, `None` when it
/// cannot be listed. A mount point with nothing mounted on it is a readable but empty directory:
/// scanning it finds zero keys and zero failures, which the trash diff would read as "every row
/// deleted". Hidden entries do not count — the scan skips them, and file browsers leave them behind
/// (`.DS_Store`).
async fn root_has_visible_entry(root: &std::path::Path) -> Option<bool> {
	let mut entries = tokio::fs::read_dir(root).await.ok()?;
	loop {
		match entries.next_entry().await {
			Ok(Some(entry)) => {
				let name = entry.file_name();
				let name = name.to_string_lossy();
				if !name.starts_with('.') && name != "@eaDir" {
					return Some(true);
				}
			}
			Ok(None) => return Some(false),
			Err(_) => return None,
		}
	}
}

/// Full scan of one local instance. Runs against the live filesystem; every manga's writes commit in their
/// own transaction (the migrate pattern), so a later failure never rolls back earlier, already-correct work.
/// `refresh_metadata` gates the metadata invalidation (changed rows are marked initialized = 0 so the
/// analysis pass re-reads embedded metadata): enumeration/reconcile always happens, metadata re-reads only
/// with the user's opt-in. `cancelled` (the task's flag) stops the per-manga loops between entries; work
/// already committed stands and the next scan continues from it. A settings write does not converge a
/// running scan on mixed inputs: it cancels the task and requeues a fresh one (see the settings endpoint)
pub async fn scan_instance(
	state: &Arc<AppState>,
	source_id: i64,
	refresh_metadata: bool,
	cancelled: &std::sync::atomic::AtomicBool,
) -> ApiResult<ScanOutcome> {
	let is_cancelled = || cancelled.load(std::sync::atomic::Ordering::SeqCst);
	let roots = state.local_dirs(source_id).await?;
	let oneshots = state.local_oneshots_dir(source_id).await?;
	let exclusions = state.local_exclusions(source_id).await?;
	let force = state.local_force_modified_time(source_id).await?;
	let persisted: Vec<PersistedManga> = sqlx::query_as(
		"SELECT id, key, trashed_at, scan_mtime, local_entry_kind FROM manga WHERE source_id = ?",
	)
	.bind(source_id)
	.fetch_all(&state.pool)
	.await?;
	// kmrs's unavailable library: a missing or unreadable root means we cannot know the state of anything
	// under it, so the scan fails outright instead of trashing on a partial view (browse treats a missing
	// root as an empty listing; the lifecycle scan must not). The same holds for a readable root with no
	// visible entries — the shape of a mount point whose disk is not mounted (kmrs's "no visible
	// entries"): its listing is zero keys and zero failures, which no downstream guard distinguishes from
	// "the user deleted everything". Only a root with live rows at risk refuses; an empty root with
	// nothing to trash is just an empty library and scans normally.
	for (index, root) in roots.iter().enumerate() {
		match tokio::fs::metadata(root).await {
			Ok(metadata) if metadata.is_dir() => {}
			_ => {
				return Err(crate::error::ApiError::conflict(
					"root_unavailable",
					format!("local root is not a readable directory: {}", root.display()),
				));
			}
		}
		if root_has_visible_entry(root).await == Some(false)
			&& persisted
				.iter()
				.any(|row| row.trashed_at.is_none() && super::root_index_of(&row.key) == index)
		{
			return Err(crate::error::ApiError::conflict(
				"root_unavailable",
				format!("local root has no visible entries (unmounted?): {}", root.display()),
			));
		}
	}
	// Index every discovered directory, shadowed copies included (N:rel keys too): the multi-root dedup is
	// a read-model rule (local_search reapplies it), not a scan input rule — a shadowed copy must be
	// scannable, analyzable and restorable on its own
	let mut keys = Vec::new();
	let mut failed = Vec::new();
	for (index, dir) in roots.iter().enumerate() {
		let (root_keys, root_failed) = super::scan_one_dir(dir, oneshots.as_deref(), &exclusions, true).await?;
		keys.extend(root_keys.into_iter().map(|rel| match index {
			0 => rel,
			_ => format!("{index}:{rel}"),
		}));
		failed.extend(root_failed.into_iter().map(|rel| match index {
			0 => rel,
			_ => format!("{index}:{rel}"),
		}));
	}
	let mut outcome = ScanOutcome {
		scanned: keys.len() as i64,
		..ScanOutcome::default()
	};
	let now = unix_now();

	let scanned: HashSet<&str> = keys.iter().map(String::as_str).collect();
	if !(keys.is_empty() && !failed.is_empty()) {
		for row in &persisted {
			if is_cancelled() {
				break;
			}
			if scanned.contains(row.key.as_str()) {
				continue;
			}
			// an excluded subtree is out of the scan's sight, not gone: its rows are protected the same way
			let lowered = row.key.to_lowercase();
			if exclusions.iter().any(|exclusion| lowered.contains(exclusion)) {
				outcome.protected += 1;
				continue;
			}
			if is_protected(&row.key, &failed) {
				outcome.protected += 1;
				continue;
			}
			// only a genuinely absent path trashes. An existing but wrong-typed entry (a regular file in the
			// manga dir's place) or an unreadable one is protected — we cannot know its state. A correctly
			// typed entry the current rules no longer claim (reclassified — e.g. the oneshots rule started
			// matching, or its chapters moved into a nested layout) trashes: the row is not failed, it is
			// no longer a manga
			let protected_entry = match super::resolve_key(&roots, &row.key) {
				Ok((dir, rel)) => match tokio::fs::metadata(dir.join(rel)).await {
					Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
					Err(_) => true,
					Ok(metadata) => {
						// the actual entry shape decides, not the key's filename suffix (a directory named
						// "Series.cbz" is still a directory): a readable directory the rules no longer claim
						// is reclassified and trashes; a regular (non-archive) file in a manga's place is
						// wrong-typed — we cannot know its state, so it is protected. An archive file the
						// oneshots rule no longer claims is reclassified too and trashes
						!metadata.is_dir() && !is_archive_name(&row.key)
					}
				},
				Err(_) => true,
			};
			if protected_entry {
				outcome.protected += 1;
				continue;
			}
			if row.trashed_at.is_some() {
				continue;
			}
			// trashing a manga trashes its chapters with it (kmrs's soft_delete_many cascade)
			let mut tx = crate::db::begin_write(&state.pool).await?;
			crate::store::manga::trash(&mut tx, row.id, now).await?;
			crate::store::chapter::trash_manga(&mut tx, row.id, now).await?;
			tx.commit().await?;
			outcome.trashed += 1;
		}
	}

	let known: HashMap<&str, &PersistedManga> = persisted.iter().map(|row| (row.key.as_str(), row)).collect();
	for key in &keys {
		if is_cancelled() {
			break;
		}
		let Some(scan) = scan_listed_entry(source_id, &roots, key, &exclusions).await else {
			outcome.protected += 1;
			continue;
		};
		let mtime = if force { scan.all_mtime_ms } else { scan.dir_mtime_ms };
		let mut tx = crate::db::begin_write(&state.pool).await?;
		match upsert_entry(&mut tx, source_id, key, known.get(key.as_str()).copied(), &scan, mtime, refresh_metadata, true).await? {
			EntryUpsert::Unchanged => {
				tx.commit().await?;
				outcome.unchanged += 1;
			}
			// a trashed row returns only under its recorded shape (manual restore answers 409 gone
			// otherwise): an entry of another kind now at the key is a different thing. An unknown kind
			// is learned here instead
			EntryUpsert::ShapeMismatch | EntryUpsert::KindUnknown => {
				outcome.protected += 1;
			}
			EntryUpsert::Done { is_new, was_trashed, reconciled, .. } => {
				tx.commit().await?;
				if is_new {
					outcome.indexed += 1;
				} else if was_trashed {
					outcome.restored += 1;
				} else {
					outcome.reconciled += 1;
				}
				outcome.chapters_trashed += reconciled.trashed;
				outcome.chapters_restored += reconciled.restored;
			}
		}
	}
	Ok(outcome)
}

/// What the entry upsert decided; the two scan paths map it differently — the full scan counts and
/// protects, the entry scan answers 409 for the blocked shapes and reports the reconcile outcome
enum EntryUpsert {
	/// The unchanged fast path: same mtime, not trashed, kind matches (a missing kind was backfilled)
	Unchanged,
	/// The entry was inserted or reconciled and its chapters are in sync
	Done {
		is_new: bool,
		was_trashed: bool,
		reconciled: crate::source::ReconcileOutcome,
	},
	/// A trashed row whose recorded kind disagrees with the entry now at the key: the full scan
	/// protects the row; the entry scan refuses to restore over a different entry (409 gone)
	ShapeMismatch,
	/// A trashed row without a recorded kind: full scans learn the kind by reconciling; entry scans
	/// refuse (restore needs the shape a full scan records first)
	KindUnknown,
}

/// The one upsert branch shared by the full scan (`scan_instance`) and the entry scan
/// (`scan_manga_entry`): identity guard, trashed-shape guard, unchanged fast path, then mark/insert +
/// chapter reconcile + the latest-updates stamp. `existing` is the caller's view of the persisted row —
/// the full scan's snapshot from scan start, the entry scan's fresh read inside this transaction.
/// `learn_unknown_kind` lets the full scan adopt a kind for rows recorded before the column existed
/// where the entry scan rejects them
#[allow(clippy::too_many_arguments)]
async fn upsert_entry(
	tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
	source_id: i64,
	key: &str,
	existing: Option<&PersistedManga>,
	scan: &super::ChapterScan,
	mtime: i64,
	refresh_metadata: bool,
	learn_unknown_kind: bool,
) -> ApiResult<EntryUpsert> {
	// A trashed row returns only under its recorded shape: an entry of another kind now at the key is
	// a different thing. An unknown kind is learned by full scans; entry scans reject it.
	if let Some(row) = existing
		&& row.trashed_at.is_some()
	{
		match row.local_entry_kind.as_deref() {
			Some(kind) if kind == scan.entry_kind => {}
			Some(_) => return Ok(EntryUpsert::ShapeMismatch),
			None if learn_unknown_kind => {}
			None => return Ok(EntryUpsert::KindUnknown),
		}
	}
	// the fast path: an untouched, non-trashed subtree skips reconciliation entirely. Trashed rows are
	// exempt — reappearance must always restore — and a NULL stored mtime (pre-index row) always
	// reconciles once so the row picks up its stamp
	if let Some(row) = existing
		&& row.trashed_at.is_none()
		&& row.scan_mtime == Some(mtime)
		&& row.local_entry_kind.as_deref().is_none_or(|kind| kind == scan.entry_kind)
	{
		if row.local_entry_kind.is_none() {
			crate::store::manga::backfill_entry_kind(&mut *tx, row.id, scan.entry_kind).await?;
		}
		return Ok(EntryUpsert::Unchanged);
	}
	let chapters: Vec<aidoku::Chapter> = scan.chapters.iter().map(super::to_aidoku_chapter).collect();
	let now = crate::model::unix_now();
	let is_existing = existing.is_some();
	let was_trashed = existing.is_some_and(|row| row.trashed_at.is_some());
	let manga_id = match existing {
		Some(row) => {
			// A changed subtree (or a restored row) reconciles; marking initialized = 0 (kmrs's
			// OUTDATED, the analysis pass re-reads embedded metadata) happens only with the caller's
			// metadata opt-in — enumeration is not metadata refresh
			crate::store::manga::mark_scanned(&mut *tx, row.id, mtime, scan.entry_kind, refresh_metadata).await?;
			row.id
		}
		None => {
			// index-level insert: leaf-name title, no metadata (initialized stays 0 for the analysis
			// pass / on-open path). updated_at stays NULL so the manga appears in latest-added but not
			// latest-updates until a content change sets it.
			crate::store::manga::insert_local(&mut *tx, source_id, key, super::title_of(key), mtime, scan.entry_kind, now).await?
		}
	};
	let reconciled = reconcile_chapters_detailed(&mut *tx, manga_id, &chapters, &scan.failed, true).await?;
	clear_zero_page_stamps(&mut *tx, manga_id).await?;
	// Only existing manga count as "updated"; a freshly inserted manga's chapters are part of its
	// initial indexing and should keep updated_at NULL so it appears in latest-added only.
	let content_changed = is_existing
		&& (reconciled.added > 0 || reconciled.trashed > 0 || reconciled.restored > 0);
	if content_changed {
		crate::store::manga::set_updated_at(&mut *tx, manga_id, now).await?;
	}
	Ok(EntryUpsert::Done { is_new: !is_existing, was_trashed, reconciled })
}

/// Entry-level scan of one manga (a refresh): directory enumeration only, never opens an archive — that
/// work belongs to the analysis pass. An unchanged subtree (same mtime, not trashed) skips chapter
/// reconciliation because only a missing original kind might need a write; a changed or reappearing one
/// reconciles and marks the manga initialized = 0 so the analysis pass re-reads its embedded metadata
/// (kmrs's OUTDATED)
pub async fn scan_manga_entry(state: &AppState, source_id: i64, manga_key: &str) -> ApiResult<()> {
	let roots = state.local_dirs(source_id).await?;
	let exclusions = state.local_exclusions(source_id).await?;
	let force = state.local_force_modified_time(source_id).await?;
	let (dir, rel) = super::resolve_key(&roots, manga_key)?;
	let scan = super::scan_chapters(dir, rel, &exclusions).await?;
	let mtime = if force { scan.all_mtime_ms } else { scan.dir_mtime_ms };
	let mut tx = crate::db::begin_write(&state.pool).await?;
	let existing: Option<PersistedManga> = sqlx::query_as(
		"SELECT id, key, trashed_at, scan_mtime, local_entry_kind FROM manga WHERE source_id = ? AND key = ?",
	)
	.bind(source_id)
	.bind(manga_key)
	.fetch_optional(&mut *tx)
	.await?;
	match upsert_entry(&mut tx, source_id, manga_key, existing.as_ref(), &scan, mtime, true, false).await? {
		EntryUpsert::Unchanged => tx.commit().await?,
		// Refresh may reclassify a live row, but a trashed row can return only under its recorded shape.
		EntryUpsert::ShapeMismatch | EntryUpsert::KindUnknown => {
			return Err(crate::error::ApiError::conflict(
				"gone",
				"the on-disk entry no longer matches the recorded manga shape",
			));
		}
		EntryUpsert::Done { .. } => {
			tx.commit().await?;
			// The analysis pass owns archive-opening work; opening or refreshing an unanalyzed manga
			// kicks it at manual priority (the per-instance dedup id makes repeats free)
			if let Err(e) = state
					.tasks()
					.enqueue(
						&format!("{KIND_ANALYZE}:{source_id}"),
						KIND_ANALYZE,
						Some(source_id),
						json!({}),
						PRIORITY_MANUAL,
					)
					.await
			{
				tracing::warn!(source_id, "enqueue analysis failed: {}", e.message());
			}
		}
	}
	Ok(())
}

/// Registers the two local task kinds on the manager (called from build_app)
pub async fn register_handlers(manager: &crate::task::TaskManager) {
	manager
		.register(KIND_SCAN, Arc::new(|run| {
			Box::pin(async move {
				let source_id = run
					.task
					.source_id
					.ok_or_else(|| crate::error::ApiError::bad_request("local_scan needs a source id"))?;
				let refresh_metadata = serde_json::from_str::<Value>(&run.task.payload)?
					.get("refreshMetadata")
					.and_then(Value::as_bool)
					.unwrap_or(false);
				if run.is_cancelled() {
					return Ok(serde_json::to_value(ScanOutcome::default())?);
				}
				// One pass per execution, no mid-scan convergence: a settings write cancels the live task
				// and requeues a fresh one (the settings endpoint cancels before enqueueing), and a newer
				// manual trigger moves the payload, which the terminal-write supersession requeues on
				let outcome = scan_instance(&run.state, source_id, refresh_metadata, run.cancel_flag()).await?;
				// A cancelled scan leaves no side effects behind it: no derived analysis either
				if !run.is_cancelled() {
					run.state
						.tasks()
						.enqueue(
							&format!("{KIND_ANALYZE}:{source_id}"),
							KIND_ANALYZE,
							Some(source_id),
							json!({}),
							PRIORITY_DERIVED,
						)
						.await?;
				}
				Ok(serde_json::to_value(outcome)?)
			})
		}))
		.await;
	manager
		.register(KIND_ANALYZE, Arc::new(|run| {
			Box::pin(async move {
				let source_id = run
					.task
					.source_id
					.ok_or_else(|| crate::error::ApiError::bad_request("local_analyze needs a source id"))?;
				super::analyze::analyze_instance(&run, source_id).await
			})
		}))
		.await;
}

/// Cancels the instance's live scan task, if any: a settings write supersedes a running scan wholesale —
/// converging it mid-flight would commit rows reconciled under the old inputs. The caller re-enqueues
/// afterwards, so a missing or already-terminal task is the normal no-op, not an error
pub async fn cancel_instance_scan(state: &AppState, source_id: i64) {
	match state.tasks().cancel(&format!("{KIND_SCAN}:{source_id}")).await {
		Ok(_) => tracing::info!(source_id, "cancelled the live local scan; a fresh one is requeued"),
		Err(e) if e.code() == "not_found" || e.code() == "task_finished" => {}
		Err(e) => tracing::warn!(source_id, "cancel local scan failed: {}", e.message()),
	}
}

/// Enqueues a scan per local instance (or just the given one); the per-instance dedup id makes a repeat
/// trigger idempotent — kmrs's "a scheduled scan never stacks up". `refresh_metadata` and a unique request id
/// ride the payload: the terminal write can tell a genuinely newer trigger apart from identical settings.
pub async fn enqueue_scan(
	state: &AppState,
	source_id: Option<i64>,
	priority: i64,
	refresh_metadata: bool,
) -> ApiResult<()> {
	let ids: Vec<i64> = match source_id {
		Some(id) => vec![id],
		None => local_instance_ids(&state.pool).await?,
	};
	for id in ids {
		state
			.tasks()
			.enqueue(
				&format!("{KIND_SCAN}:{id}"),
				KIND_SCAN,
				Some(id),
				json!({ "refreshMetadata": refresh_metadata, "requestId": next_scan_request_id() }),
				priority,
			)
			.await?;
	}
	Ok(())
}

async fn local_instance_ids(pool: &SqlitePool) -> ApiResult<Vec<i64>> {
	let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM source WHERE kind = 'local' AND enabled = 1 ORDER BY id")
		.fetch_all(pool)
		.await?;
	Ok(ids)
}

const SCHEDULE_TICK: std::time::Duration = std::time::Duration::from_secs(60);

/// The scan scheduler (BackupScheduler's shape): a minute tick re-reads the config interval, and due means
/// now - last scan >= interval. The interval is deployment-level config (local_scan_secs), not a setting —
/// 0 keeps the loop inert
pub async fn run_scheduler(state: Arc<AppState>) {
	let mut ticker = tokio::time::interval(SCHEDULE_TICK);
	// interval's first tick completes immediately; the first check waits a full tick
	ticker.tick().await;
	loop {
		ticker.tick().await;
		if let Err(e) = run_scheduled_if_due(&state).await {
			tracing::warn!("scheduled local scan failed: {}", e.message());
		}
	}
}

async fn run_scheduled_if_due(state: &Arc<AppState>) -> ApiResult<bool> {
	let interval = state.config.local_scan_secs;
	if interval == 0 {
		return Ok(false);
	}
	let now = unix_now();
	let last = server_state::time(&state.pool, LOCAL_LAST_SCAN_AT).await?;
	let due = last.is_none_or(|at| now.saturating_sub(at) >= i64::try_from(interval).unwrap_or(i64::MAX));
	if !due {
		return Ok(false);
	}
	// Stamp before enqueueing: a crash between them would otherwise double-run; at worst the stamp stands
	// and the next tick is one interval later
	server_state::set_time(&state.pool, LOCAL_LAST_SCAN_AT, now).await?;
	enqueue_scan(state, None, PRIORITY_SCHEDULED, false).await?;
	tracing::info!("scheduled local scan enqueued");
	Ok(true)
}

/// Boot hook for local_scan_on_startup
pub async fn enqueue_startup_scan(state: &AppState) -> ApiResult<()> {
	if state.config.local_scan_on_startup {
		enqueue_scan(state, None, PRIORITY_SCHEDULED, false).await?;
	}
	Ok(())
}

