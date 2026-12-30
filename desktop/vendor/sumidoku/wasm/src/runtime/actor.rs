use crate::error::{Error, Result};
use crate::features::SourceFeatures;
use crate::source::{ImageRequestSpec, SourceConfig, SourceInstance};
use crate::reach::Reach;
use crate::runtime::held;
use crate::runtime::stop::{Stop, StopOnDrop};
use crate::runtime::store::DefaultValue;
use aidoku::{Chapter, Manga, MangaPageResult, Page, PageContext, Setting};
use std::collections::{BTreeMap, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;
use tokio::sync::{Semaphore, mpsc, oneshot};

type Job = Box<dyn FnOnce(&mut SourceInstance) + Send>;

enum Cmd {
	Job(Job),
}

/// What the per-call log line reports as `entries`; the default is None for results
/// where a count is meaningless (login, notification, image bytes, URLs)
trait CallEntries {
	fn entries(&self) -> Option<usize> {
		None
	}
}

impl CallEntries for MangaPageResult {
	fn entries(&self) -> Option<usize> {
		Some(self.entries.len())
	}
}

impl CallEntries for Manga {
	fn entries(&self) -> Option<usize> {
		self.chapters.as_ref().map(Vec::len)
	}
}

impl CallEntries for Vec<Page> {
	fn entries(&self) -> Option<usize> {
		Some(self.len())
	}
}

impl CallEntries for Vec<Setting> {
	fn entries(&self) -> Option<usize> {
		Some(self.len())
	}
}

impl CallEntries for Vec<u8> {}
impl CallEntries for String {}
impl CallEntries for bool {}
impl CallEntries for () {}
impl CallEntries for ImageRequestSpec {}

/// Room for wasmi, which turns a source's calls into calls of its own, and for the parsers of pages and scripts, which
/// call themselves for whatever lies in something else. Only what's used takes memory
const STACK: usize = 64 << 20;

/// How many threads a source may have. It has one, and another for as long as an old one is busy with something that can't
/// be stopped (`stop`), such as a script that takes minutes to read. More of those and it has to wait
const THREADS_MAX: usize = 4;

static THREADS: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

/// One of them, given back when the thread ends
struct Thread(String);

impl Thread {
	fn of(key: &str) -> Option<Self> {
		let mut all = THREADS.lock().unwrap_or_else(PoisonError::into_inner);
		let count = all.entry(key.to_string()).or_default();
		(*count < THREADS_MAX).then(|| {
			*count += 1;
			Self(key.to_string())
		})
	}
}

impl Drop for Thread {
	fn drop(&mut self) {
		let mut all = THREADS.lock().unwrap_or_else(PoisonError::into_inner);
		if let Some(count) = all.get_mut(&self.0) {
			*count -= 1;
			if *count == 0 {
				all.remove(&self.0);
			}
		}
	}
}

struct Inner {
	tx: mpsc::Sender<Cmd>,
	/// Every call has one too, so what's under way when an instance is swapped still ends well
	stop: Arc<StopOnDrop>,
}

/// Per-source actor handle. All export calls go over mpsc to a dedicated OS thread and run
/// serially — serial within a source, parallel across sources; instances are long-lived and
/// restart swaps the thread and rebuilds.
pub struct SourceHandle {
	key: String,
	config: Arc<RwLock<SourceConfig>>,
	// Reads and writes are both short critical sections; the lock is never held across an await
	inner: Arc<RwLock<Inner>>,
	features: Arc<RwLock<SourceFeatures>>,
	semaphore: Arc<Semaphore>,
	/// Per-source call admission cap derived from the manifest's config.maximumParallelRequests; None means only the global cap applies
	source_semaphore: Option<Arc<Semaphore>>,
	call_timeout: Duration,
}

impl SourceHandle {
	pub async fn spawn_with_source_limit(
		config: SourceConfig,
		semaphore: Arc<Semaphore>,
		source_semaphore: Option<Arc<Semaphore>>,
	) -> Result<(Self, SourceFeatures)> {
		let inner = Self::spawn_actor(&config).await?;
		let features = inner.1?;
		let call_timeout = config.limits.call_timeout;
		let handle = Self {
			key: config.key.clone(),
			config: Arc::new(RwLock::new(config)),
			inner: Arc::new(RwLock::new(inner.0)),
			features: Arc::new(RwLock::new(features.clone())),
			semaphore,
			source_semaphore,
			call_timeout,
		};
		Ok((handle, features))
	}

	async fn spawn_actor(config: &SourceConfig) -> Result<(Inner, Result<SourceFeatures>)> {
		let (tx, mut rx) = mpsc::channel::<Cmd>(64);
		let (init_tx, init_rx) = oneshot::channel::<Result<SourceFeatures>>();
		let config = config.clone();
		let guard = Arc::new(StopOnDrop::default());
		let stop: Stop = guard.0.clone();
		let thread = Thread::of(&config.key).ok_or_else(|| Error::Instance("the source is still busy with what it was asked before".into()))?;
		std::thread::Builder::new()
			.name(format!("source-{}", config.key))
			.stack_size(STACK)
			.spawn(move || {
				let _thread = thread;
				stop.listen();
				let mut instance = match SourceInstance::build(&config) {
					Ok(instance) => {
						let _ = init_tx.send(Ok(instance.features.clone()));
						instance
					}
					Err(e) => {
						let _ = init_tx.send(Err(e));
						return;
					}
				};
				while let Some(cmd) = rx.blocking_recv() {
					match cmd {
						Cmd::Job(job) => {
							if catch_unwind(AssertUnwindSafe(|| job(&mut instance))).is_err() {
								// After a host import panics, the instance state is untrustworthy; the thread exits and the upper layer restarts
								break;
							}
							// One that has kept almost all it may starts afresh, and so does one that was stopped
							if stop.is_set() || !held::room(held::MAX / 8) {
								break;
							}
						}
					}
				}
			})
			.map_err(|e| Error::Instance(format!("spawn actor thread: {e}")))?;
		let init = tokio::time::timeout(Duration::from_secs(120), init_rx)
			.await
			.map_err(|_| Error::Instance("actor init timeout".into()))?
			.map_err(|_| Error::Instance("actor init channel closed".into()))?;
		Ok((Inner { tx, stop: guard }, init))
	}

	pub fn key(&self) -> &str {
		&self.key
	}

	/// This source's default Accept-Language (derived from the source languages); the server's direct cover/page fetches reuse the same value
	pub fn accept_language(&self) -> String {
		self.config.read().expect("config lock").accept_language.clone()
	}

	/// Whether its thread is still there. One that ended starts again at the next call, but with the settings and
	/// cookies it had at its start
	pub fn is_alive(&self) -> bool {
		!self.inner.read().expect("inner lock").tx.is_closed()
	}

	/// Where this source may go; what the server fetches for it goes no further
	pub fn reach(&self) -> Reach {
		self.config.read().expect("config lock").reach.clone()
	}

	pub fn features(&self) -> SourceFeatures {
		self.features.read().expect("features lock").clone()
	}

	async fn call<T: Send + 'static + CallEntries>(
		&self,
		op: &'static str,
		job: impl FnOnce(&mut SourceInstance) -> Result<T> + Send + 'static,
	) -> Result<T> {
		// Take the per-source cap before occupying the global one: a source that declares
		// maximumParallelRequests is pushed back at the entrance instead of consuming a
		// global permit while queued
		let _source_permit = match &self.source_semaphore {
			Some(sem) => Some(
				sem.clone()
					.acquire_owned()
					.await
					.map_err(|_| Error::Instance("source call semaphore closed".into()))?,
			),
			None => None,
		};
		let _permit = self
			.semaphore
			.clone()
			.acquire_owned()
			.await
			.map_err(|_| Error::Instance("call semaphore closed".into()))?;
		let (reply_tx, reply_rx) = oneshot::channel::<Result<T>>();
		let current = || {
			let inner = self.inner.read().expect("inner lock");
			(inner.tx.clone(), inner.stop.clone())
		};
		let (mut tx, mut stop) = current();
		// The last call ended the thread
		if tx.is_closed() {
			let defaults = self.config.read().expect("config lock").defaults.clone();
			self.restart(defaults).await?;
			(tx, stop) = current();
		}
		let start = std::time::Instant::now();
		if tx
			.send(Cmd::Job(Box::new(move |instance| {
				// Cancelling the caller also cancels work still waiting in the actor queue. A job already
				// executing cannot be preempted, but a disconnected search must not run every queued call.
				if reply_tx.is_closed() {
					return;
				}
				let _ = reply_tx.send(job(instance));
			})))
			.await
			.is_err()
		{
			let result = Err(Error::Instance("actor thread dead".into()));
			self.log_outcome(op, start.elapsed(), &result);
			return result;
		}
		let result = match tokio::time::timeout(self.call_timeout, reply_rx).await {
			Ok(Ok(result)) => result,
			// Another call took too long, and this one was behind it
			Ok(Err(_closed)) if stop.0.is_set() => Err(Error::Timeout),
			Ok(Err(_closed)) => Err(Error::Trap("source call panicked".into())),
			Err(_elapsed) => {
				stop.0.set();
				let result = Err(Error::Timeout);
				// Logged before the rebuild so the duration reflects the call itself
				self.log_outcome(op, start.elapsed(), &result);
				// Timeout circuit breaker: the old thread may be stuck inside a host call, so swap the thread and rebuild the instance
				let defaults = self.config.read().expect("config lock").defaults.clone();
				let _ = self.restart(defaults).await;
				return result;
			}
		};
		self.log_outcome(op, start.elapsed(), &result);
		result
	}

	/// One structured line per source call, at the chokepoint every op funnels through;
	/// errors go through log_safe because guest/reqwest text can carry full URLs
	fn log_outcome<T: CallEntries>(&self, op: &'static str, dur: Duration, result: &Result<T>) {
		let dur_ms = dur.as_millis() as u64;
		match result {
			Ok(value) => {
				if let Some(entries) = value.entries() {
					tracing::info!(source = %self.key, op = %op, dur_ms, entries, "source call");
				} else {
					tracing::info!(source = %self.key, op = %op, dur_ms, "source call");
				}
			}
			Err(e) => {
				let error = e.log_safe();
				tracing::warn!(source = %self.key, op = %op, dur_ms, error = error.as_str(), "source call");
			}
		}
	}

	pub async fn restart(&self, defaults: HashMap<String, DefaultValue>) -> Result<SourceFeatures> {
		let (cookies, reach) = {
			let config = self.config.read().expect("config lock");
			(config.cookies.clone(), config.reach.clone())
		};
		self.restart_with(defaults, cookies, reach).await
	}

	/// Rebuild the instance with new defaults and cookie jar; clear-cache / settings changes go through here
	pub async fn restart_with(
		&self,
		defaults: HashMap<String, DefaultValue>,
		cookies: HashMap<String, HashMap<String, String>>,
		reach: Reach,
	) -> Result<SourceFeatures> {
		let config = {
			let mut guard = self.config.write().expect("config lock");
			guard.defaults = defaults;
			guard.cookies = cookies;
			guard.reach = reach;
			guard.clone()
		};
		let (inner, init) = Self::spawn_actor(&config).await?;
		let features = init?;
		// The old tx disconnects as Inner is swapped out; the old thread exits once it finishes its current job (bounded by fuel)
		*self.inner.write().expect("inner lock") = inner;
		*self.features.write().expect("features lock") = features.clone();
		Ok(features)
	}

	pub async fn shutdown(self) {
		let mut guard = self.inner.write().expect("inner lock");
		let (tx, _) = mpsc::channel::<Cmd>(1);
		guard.tx = tx;
	}

	pub async fn get_search_manga_list(
		&self,
		query: Option<String>,
		page: i32,
	) -> Result<MangaPageResult> {
		self.call("search", move |i| i.get_search_manga_list(query, page)).await
	}

	pub async fn get_manga_update(
		&self,
		manga: Manga,
		needs_details: bool,
		needs_chapters: bool,
	) -> Result<Manga> {
		self.call("manga_update", move |i| i.get_manga_update(&manga, needs_details, needs_chapters))
			.await
	}

	pub async fn get_page_list(&self, manga: Manga, chapter: Chapter) -> Result<Vec<Page>> {
		self.call("page_list", move |i| i.get_page_list(&manga, &chapter)).await
	}

	pub async fn get_settings(&self) -> Result<Vec<Setting>> {
		self.call("settings", |i| i.get_settings()).await
	}

	pub async fn get_base_url(&self) -> Result<String> {
		self.call("base_url", |i| i.get_base_url()).await
	}

	pub async fn handle_notification(&self, key: String) -> Result<()> {
		self.call("notification", move |i| i.handle_notification(&key)).await
	}

	pub async fn handle_basic_login(
		&self,
		key: String,
		username: String,
		password: String,
	) -> Result<bool> {
		self.call("basic_login", move |i| i.handle_basic_login(&key, &username, &password))
			.await
	}

	pub async fn handle_web_login(&self, key: String, cookies: HashMap<String, String>) -> Result<bool> {
		self.call("web_login", move |i| i.handle_web_login(&key, &cookies)).await
	}

	pub async fn handle_key_migration(
		&self,
		kind: i32,
		manga_key: String,
		chapter_key: Option<String>,
	) -> Result<String> {
		self.call("key_migration", move |i| {
			i.handle_key_migration(kind, &manga_key, chapter_key.as_deref())
		})
		.await
	}

	pub async fn get_image_request(
		&self,
		url: String,
		context: Option<PageContext>,
	) -> Result<ImageRequestSpec> {
		self.call("image_request", move |i| i.get_image_request(&url, context.as_ref()))
			.await
	}

	/// Resolve the in-source handle of a PageContent::Image back into PNG bytes and reclaim the rid
	pub async fn take_page_image(&self, rid: i32) -> Result<Vec<u8>> {
		self.call("take_page_image", move |i| i.take_image_png(rid)).await
	}

	pub async fn process_page_image(
		&self,
		input: crate::source::ProcessImageInput,
		context: Option<PageContext>,
	) -> Result<Vec<u8>> {
		self.call("process_page_image", move |i| i.process_page_image(input, context.as_ref()))
			.await
	}

	pub async fn process_cover_image(&self, input: crate::source::ProcessImageInput) -> Result<Vec<u8>> {
		self.call("process_cover_image", move |i| i.process_cover_image(input)).await
	}
}
