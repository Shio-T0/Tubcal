use crate::error::{ApiError, ApiResult};
use crate::model::unix_now;
use crate::state::AppState;
use serde_json::Value;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

/// kmrs priorities: a manual trigger preempts scheduled work, and work derived from a scan trails both
pub const PRIORITY_MANUAL: i64 = 8;
pub const PRIORITY_SCHEDULED: i64 = 4;
pub const PRIORITY_DERIVED: i64 = 1;

const STATUS_DONE: &str = "done";
const STATUS_FAILED: &str = "failed";
const STATUS_CANCELLED: &str = "cancelled";
const TERMINAL: [&str; 3] = [STATUS_DONE, STATUS_FAILED, STATUS_CANCELLED];

/// Finished rows kept for inspection; older ones are pruned as new tasks finish
const FINISHED_KEEP: i64 = 100;
/// Page size for keyset candidate selection: the cursor advances past failed rows too,
/// so they cannot hide runnable work behind them
const PICK_PAGE: i64 = 64;
/// How long a failed dispatch waits before trying again
const DISPATCH_RETRY: Duration = Duration::from_secs(1);

const COLUMNS: &str = "id, kind, source_id, payload, priority, status, created_at";

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct TaskRow {
	pub id: String,
	pub kind: String,
	pub source_id: Option<i64>,
	/// JSON text
	pub payload: String,
	pub priority: i64,
	pub status: String,
	pub created_at: i64,
}

impl TaskRow {
	pub fn is_terminal(&self) -> bool {
		TERMINAL.contains(&self.status.as_str())
	}
}

/// One execution: the full app state, the row snapshot as dispatched, and the cancellation flag.
/// Handlers that iterate items must check is_cancelled between items; the flag wins over the outcome
/// either way, so a handler that never checks still ends up cancelled once finished.
pub struct TaskRun {
	pub state: Arc<AppState>,
	pub task: TaskRow,
	cancelled: Arc<AtomicBool>,
}

impl TaskRun {
	pub fn is_cancelled(&self) -> bool {
		self.cancelled.load(Ordering::SeqCst)
	}

	/// The raw flag for a handler that passes cancellation into a helper's own loop (e.g. scan_instance)
	pub fn cancel_flag(&self) -> &AtomicBool {
		&self.cancelled
	}
}

pub type Handler =
	Arc<dyn Fn(TaskRun) -> Pin<Box<dyn Future<Output = ApiResult<Value>> + Send>> + Send + Sync>;

struct Inner {
	handlers: HashMap<String, Handler>,
	/// Group key → owning task id: a local source id, or 0 for the global (whole-library) group.
	/// A global task conflicts with every running task; a source task conflicts with its own source
	/// and with the global group (kmrs GROUP_ID semantics, with 0 reserved — real source ids start
	/// at 1). The owning id lets a finished execution remove only its own registration
	running_groups: HashMap<i64, String>,
	cancels: HashMap<String, Arc<AtomicBool>>,
	active: usize,
}

/// Persistent task queue: rows in the `task` table are the queue, so pending work survives a restart.
/// The in-memory side is only the dispatcher state (running groups, cancel flags)
pub struct TaskManager {
	pool: SqlitePool,
	// Weak prevents a reference cycle: AppState holds this manager through a OnceCell
	state: Weak<AppState>,
	wake: Notify,
	inner: Mutex<Inner>,
	workers: usize,
}

impl TaskManager {
	pub fn new(state: &Arc<AppState>) -> Arc<Self> {
		Arc::new(Self {
			pool: state.pool.clone(),
			state: Arc::downgrade(state),
			wake: Notify::new(),
			inner: Mutex::new(Inner {
				handlers: HashMap::new(),
				running_groups: HashMap::new(),
				cancels: HashMap::new(),
				active: 0,
			}),
			workers: state.config.task_pool_size.max(1),
		})
	}

	pub async fn register(&self, kind: &str, handler: Handler) {
		self.inner.lock().await.handlers.insert(kind.to_string(), handler);
	}

	/// Upsert by id. A live (pending/running) task keeps its identity — kind, source and status stay
	/// with the execution that owns them — and only gains priority; a terminal row is requeued fresh
	/// with the new trigger's identity and priority (a manual run must not permanently promote later
	/// scheduled runs). The payload, however, always reflects the newest trigger: a manual
	/// `refreshMetadata = true` (or a settings rescan) requested while the same task is live must not
	/// be acknowledged and then lost — the terminal write requeues the task when the live payload
	/// moved past the executing one (one-outstanding-execution does not discard newer work)
	pub async fn enqueue(
		&self,
		id: &str,
		kind: &str,
		source_id: Option<i64>,
		payload: Value,
		priority: i64,
	) -> ApiResult<()> {
		// Requeues and cancellations share this lock, so an older cancel cannot overtake new work
		let _inner = self.inner.lock().await;
		sqlx::query(
			"INSERT INTO task (id, kind, source_id, payload, priority, status, created_at)
			 VALUES (?, ?, ?, ?, ?, 'pending', ?)
			 ON CONFLICT (id) DO UPDATE SET
				priority = CASE WHEN task.status IN ('done', 'failed', 'cancelled') THEN excluded.priority ELSE MAX(task.priority, excluded.priority) END,
				kind = CASE WHEN task.status IN ('done', 'failed', 'cancelled') THEN excluded.kind ELSE task.kind END,
				source_id = CASE WHEN task.status IN ('done', 'failed', 'cancelled') THEN excluded.source_id ELSE task.source_id END,
				payload = excluded.payload,
				status = CASE WHEN task.status IN ('done', 'failed', 'cancelled') THEN 'pending' ELSE task.status END,
				created_at = CASE WHEN task.status IN ('done', 'failed', 'cancelled') THEN excluded.created_at ELSE task.created_at END,
				started_at = CASE WHEN task.status IN ('done', 'failed', 'cancelled') THEN NULL ELSE task.started_at END,
				finished_at = CASE WHEN task.status IN ('done', 'failed', 'cancelled') THEN NULL ELSE task.finished_at END,
				error = CASE WHEN task.status IN ('done', 'failed', 'cancelled') THEN NULL ELSE task.error END,
				result = CASE WHEN task.status IN ('done', 'failed', 'cancelled') THEN NULL ELSE task.result END",
		)
		.bind(id)
		.bind(kind)
		.bind(source_id)
		.bind(payload.to_string())
		.bind(priority)
		.bind(unix_now())
		.execute(&self.pool)
		.await?;
		self.wake.notify_one();
		Ok(())
	}

	async fn get(&self, id: &str) -> ApiResult<Option<TaskRow>> {
		let row = sqlx::query_as(&format!("SELECT {COLUMNS} FROM task WHERE id = ?"))
			.bind(id)
			.fetch_optional(&self.pool)
			.await?;
		Ok(row)
	}

	/// Filtered in memory: the table is bounded by FINISHED_KEEP plus live work
	pub async fn list(&self, statuses: &[String]) -> ApiResult<Vec<TaskRow>> {
		let mut rows: Vec<TaskRow> = sqlx::query_as(&format!(
			"SELECT {COLUMNS} FROM task
			 ORDER BY CASE status WHEN 'running' THEN 0 WHEN 'pending' THEN 1 ELSE 2 END,
				priority DESC, created_at ASC, finished_at DESC"
		))
		.fetch_all(&self.pool)
		.await?;
		rows.retain(|row| statuses.contains(&row.status));
		Ok(rows)
	}

	/// One atomic transition for pending and running alike: the row goes cancelled and the running
	/// handler's flag is set so it can stop between items. The worker's terminal write is guarded on
	/// status = 'running' and loses to this row state, so a mid-flight cancel can never be overwritten
	/// by a late done. Losing the race to a terminal transition re-reads and answers 409
	pub async fn cancel(&self, id: &str) -> ApiResult<()> {
		let inner = self.inner.lock().await;
		let row = self.get(id).await?.ok_or_else(|| ApiError::not_found("task not found"))?;
		if row.is_terminal() {
			return Err(ApiError::conflict("task_finished", "task already finished"));
		}
		let updated = sqlx::query(
			"UPDATE task SET status = 'cancelled', finished_at = ? WHERE id = ? AND status IN ('pending', 'running')",
		)
		.bind(unix_now())
		.bind(id)
		.execute(&self.pool)
		.await?;
		if updated.rows_affected() == 0 {
			return Err(ApiError::conflict("task_finished", "task already finished"));
		}
		// A pending→running race can install the flag after the first read, so set whatever is registered now
		if let Some(flag) = inner.cancels.get(id) {
			flag.store(true, Ordering::SeqCst);
		}
		self.wake.notify_one();
		drop(inner);
		self.trim_finished().await?;
		Ok(())
	}

	/// Boot recovery: a task left running by a dead process goes back to pending and is re-dispatched
	/// (handlers must tolerate re-execution)
	pub async fn recover(&self) -> Result<(), sqlx::Error> {
		sqlx::query("UPDATE task SET status = 'pending', started_at = NULL WHERE status = 'running'")
			.execute(&self.pool)
			.await?;
		self.wake.notify_one();
		Ok(())
	}

	pub async fn run(self: Arc<Self>) {
		loop {
			self.dispatch().await;
			self.wake.notified().await;
		}
	}

	async fn dispatch(self: &Arc<Self>) {
		loop {
			match self.pick_next(None).await {
				Ok(Some((task, handler, cancelled))) => {
					let manager = self.clone();
					tokio::spawn(async move {
						manager.execute(task, handler, cancelled).await;
					});
				}
				Ok(None) => break,
				Err(e) => {
					tracing::warn!("task dispatch failed: {}", e.message());
					// Nothing else may wake the dispatcher, and pending work would sit until something did
					let manager = self.clone();
					tokio::spawn(async move {
						tokio::time::sleep(DISPATCH_RETRY).await;
						manager.wake.notify_one();
					});
					break;
				}
			}
		}
	}

	async fn pick_next(
		self: &Arc<Self>,
		after: Option<(i64, i64, String)>,
	) -> ApiResult<Option<(TaskRow, Handler, Arc<AtomicBool>)>> {
		let mut after = after;
		loop {
			let mut inner = self.inner.lock().await;
			if inner.active >= self.workers {
				return Ok(None);
			}
			let cursor = after.as_ref();
			let candidates: Vec<TaskRow> = sqlx::query_as(&format!(
				"SELECT {COLUMNS} FROM task WHERE status = 'pending'
				 AND (? IS NULL OR priority < ? OR (priority = ? AND created_at > ?) OR (priority = ? AND created_at = ? AND id > ?))
				 ORDER BY priority DESC, created_at ASC, id ASC LIMIT ?"
			))
			.bind(cursor.map(|c| c.0))
			.bind(cursor.map(|c| c.0))
			.bind(cursor.map(|c| c.0))
			.bind(cursor.map(|c| c.0))
			.bind(cursor.map(|c| c.1))
			.bind(cursor.map(|c| c.1))
			.bind(cursor.map(|c| c.2.clone()))
			.bind(PICK_PAGE)
			.fetch_all(&self.pool)
			.await?;
			if candidates.is_empty() {
				return Ok(None);
			}
			let next = candidates.last().map(|task| (task.priority, task.created_at, task.id.clone()));
			for task in candidates {
				let group = task.source_id.unwrap_or(0);
				let blocked = if group == 0 {
					!inner.running_groups.is_empty()
				} else {
					inner.running_groups.contains_key(&group) || inner.running_groups.contains_key(&0)
				};
				if blocked {
					continue;
				}
				let Some(handler) = inner.handlers.get(&task.kind).cloned() else {
					// A kind this build does not know (a downgrade over a newer database) must not sit
					// pending forever: fail it visibly instead
					sqlx::query("UPDATE task SET status = 'failed', finished_at = ?, error = ? WHERE id = ? AND status = 'pending'")
					.bind(unix_now())
					.bind(format!("no handler registered for task kind {}", task.kind))
					.bind(&task.id)
					.execute(&self.pool)
					.await?;
					self.trim_finished().await?;
					continue;
				};
				// A cancel can land between the SELECT and this UPDATE; the status guard loses that race safely
				let started: Option<TaskRow> = sqlx::query_as(&format!(
					"UPDATE task SET status = 'running', started_at = ? WHERE id = ? AND status = 'pending' RETURNING {COLUMNS}"
				))
				.bind(unix_now())
				.bind(&task.id)
				.fetch_optional(&self.pool)
				.await?;
				let Some(task) = started else {
					continue;
				};
				inner.active += 1;
				inner.running_groups.insert(group, task.id.clone());
				let cancelled = Arc::new(AtomicBool::new(false));
				inner.cancels.insert(task.id.clone(), cancelled.clone());
				return Ok(Some((task, handler, cancelled)));
			}
			// A full blocked page must not spin or recurse the dispatcher while it advances the cursor
			after = next;
			drop(inner);
			tokio::task::yield_now().await;
		}
	}

	async fn execute(self: Arc<Self>, task: TaskRow, handler: Handler, cancelled: Arc<AtomicBool>) {
		let group = task.source_id.unwrap_or(0);
		let outcome = match self.state.upgrade() {
			Some(state) => {
				let run = handler(TaskRun {
					state,
					task: task.clone(),
					cancelled: cancelled.clone(),
				});
				// One more spawn so a panicking handler lands on a JoinError instead of skipping cleanup
				match tokio::spawn(run).await {
					Ok(outcome) => outcome,
					Err(e) => Err(ApiError::internal(format!("task panicked: {e}"))),
				}
			}
			None => Err(ApiError::internal("app state gone")),
		};
		let (status, result, error) = if cancelled.load(Ordering::SeqCst) {
			(STATUS_CANCELLED, None, None)
		} else {
			match outcome {
				Ok(value) => (STATUS_DONE, Some(value.to_string()), None),
				Err(e) => (STATUS_FAILED, None, Some(e.message().to_string())),
			}
		};
		let mut inner = self.inner.lock().await;
		// A newer local-scan request can arrive after the handler's last checkpoint. Requeue instead of
		// completing the older request; an unchanged payload still takes the normal terminal path.
		let requeued = task.kind == "local_scan"
			&& sqlx::query(
				"UPDATE task SET status = 'pending', started_at = NULL, finished_at = NULL, result = NULL, error = NULL
				 WHERE id = ? AND status = 'running' AND payload <> ?",
			)
			.bind(&task.id)
			.bind(&task.payload)
			.execute(&self.pool)
			.await
			.map(|done| done.rows_affected() > 0)
			.unwrap_or_else(|e| {
				tracing::warn!(task = %task.id, "task supersession check failed: {e}");
				false
			});
		if !requeued {
			// The terminal write belongs to this execution only: a cancel that landed mid-flight already
			// wrote 'cancelled'
			let finished = sqlx::query(
				"UPDATE task SET status = ?, finished_at = ?, result = ?, error = ? WHERE id = ? AND status = 'running'",
			)
			.bind(status)
			.bind(unix_now())
			.bind(result)
			.bind(error)
			.bind(&task.id)
			.execute(&self.pool)
			.await;
			if let Err(e) = finished {
				tracing::warn!(task = %task.id, "task finish write failed: {e}");
			}
			if let Err(e) = self.trim_finished().await {
				tracing::warn!("task history trim failed: {e}");
			}
		}
		inner.active -= 1;
		// A terminal requeue can already have dispatched the next execution of this group or id:
		// remove only the registrations this execution owns
		if inner.running_groups.get(&group) == Some(&task.id) {
			inner.running_groups.remove(&group);
		}
		if let Some(flag) = inner.cancels.get(&task.id)
			&& Arc::ptr_eq(flag, &cancelled)
		{
			inner.cancels.remove(&task.id);
		}
		drop(inner);
		self.wake.notify_one();
	}

	async fn trim_finished(&self) -> Result<(), sqlx::Error> {
		sqlx::query(
			"DELETE FROM task WHERE status IN ('done', 'failed', 'cancelled') AND id NOT IN (
				SELECT id FROM task WHERE status IN ('done', 'failed', 'cancelled')
				ORDER BY finished_at DESC, id DESC LIMIT ?
			)",
		)
		.bind(FINISHED_KEEP)
		.execute(&self.pool)
		.await?;
		Ok(())
	}
}
