//! Share simultaneous reads without holding the cache lock over network I/O.
//! Account changes detach outstanding requests so old results cannot be reused.
use super::*;
use std::sync::{OnceLock, Weak};

type Flight = OnceLock<Result<Arc<Value>, ReadError>>;

#[derive(Default)]
struct Entries {
    ready: HashMap<String, (Instant, Arc<Value>)>,
    pending: HashMap<String, Weak<Flight>>,
    generation: u64,
}

#[derive(Default)]
pub(super) struct Cache(Mutex<Entries>);

impl Cache {
    /// Callers must serialize reads of this key with removal.
    pub fn remove(&self, key: &str) {
        self.0.lock().unwrap().ready.remove(key);
    }

    pub fn clear(&self) {
        let mut entries = self.0.lock().unwrap();
        entries.ready.clear();
        entries.pending.clear();
        entries.generation = entries.generation.wrapping_add(1);
    }

    pub fn get(
        &self,
        key: String,
        ttl: u64,
        fetch: impl FnOnce() -> Result<Value>,
    ) -> Result<Value> {
        self.shared(key, ttl, fetch).map(Arc::unwrap_or_clone)
    }

    /// On a provider rate limit, keep the last matching page available to
    /// the UI. Never treat it as fresh or serve it on authorization errors.
    pub fn page(
        &self,
        key: String,
        ttl: u64,
        fetch: impl FnOnce() -> Result<Value>,
    ) -> Result<Value> {
        self.get(key.clone(), ttl, fetch).map_err(|error| {
            let mut error = ReadError::from(error);
            if error.rate_limited {
                let entries = self.0.lock().unwrap();
                if let Some((at, page)) = entries.ready.get(&key)
                    && at.elapsed() < Duration::from_secs(15 * 60)
                {
                    error.previous_page = Some(page.clone());
                }
            }
            error.into()
        })
    }

    pub fn shared(
        &self,
        key: String,
        ttl: u64,
        fetch: impl FnOnce() -> Result<Value>,
    ) -> Result<Arc<Value>> {
        let (generation, flight) = {
            let mut entries = self.0.lock().unwrap();
            if let Some((at, data)) = entries.ready.get(&key)
                && at.elapsed() < Duration::from_secs(ttl)
            {
                return Ok(data.clone());
            }
            let flight = entries
                .pending
                .get(&key)
                .and_then(Weak::upgrade)
                .unwrap_or_else(|| {
                    entries.pending.retain(|_, f| f.strong_count() > 0);
                    let f = Arc::new(Flight::new());
                    entries.pending.insert(key.clone(), Arc::downgrade(&f));
                    f
                });
            (entries.generation, flight)
        };
        let result = flight.get_or_init(|| {
            let data = Arc::new(fetch().map_err(ReadError::from)?);
            let mut entries = self.0.lock().unwrap();
            if entries.generation == generation {
                if entries.ready.len() >= 96
                    && !entries.ready.contains_key(&key)
                    && let Some(old) = entries
                        .ready
                        .iter()
                        .min_by_key(|(_, e)| e.0)
                        .map(|(k, _)| k.clone())
                {
                    entries.ready.remove(&old);
                }
                entries.ready.insert(key, (Instant::now(), data.clone()));
            }
            Ok(data)
        });
        ensure!(
            self.0.lock().unwrap().generation == generation,
            "The data changed. Try again."
        );
        result.clone().map_err(anyhow::Error::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_rate_limit_can_recover_the_matching_page() {
        let cache = Cache::default();
        let limit = || {
            Err(ReadError {
                message: "HTTP 429".into(),
                retry_after: Some(Duration::from_secs(9)),
                previous_page: None,
                rate_limited: true,
            }
            .into())
        };
        let first = cache
            .page("account:feed".into(), 120, || Ok(json!({"items":[1]})))
            .unwrap();
        let failed = |key: &str| ReadError::from(cache.page(key.into(), 0, limit).unwrap_err());
        let error = failed("account:feed");
        assert_eq!(error.previous_page.as_deref(), Some(&first));
        assert_eq!(error.retry_after, Some(Duration::from_secs(9)));
        assert!(failed("other:feed").previous_page.is_none());
        let denied = cache
            .page("account:feed".into(), 0, || bail!("HTTP 403"))
            .unwrap_err();
        assert!(ReadError::from(denied).previous_page.is_none());
        cache.clear();
        assert!(failed("account:feed").previous_page.is_none());
    }

    #[test]
    fn a_failed_read_keeps_retry_metadata_and_does_not_poison_the_cache() {
        let cache = Cache::default();
        let err = cache
            .get("feed".into(), 120, || {
                Err(ReadError {
                    message: "HTTP 429".into(),
                    retry_after: Some(Duration::from_secs(8)),
                    previous_page: None,
                    rate_limited: true,
                }
                .into())
            })
            .unwrap_err();
        assert_eq!(
            ReadError::from(err).retry_after,
            Some(Duration::from_secs(8))
        );
        assert_eq!(cache.get("feed".into(), 120, || Ok(json!(42))).unwrap(), 42);
    }

    #[test]
    fn concurrent_reads_share_one_result() {
        let cache = Cache::default();
        let start = std::sync::Barrier::new(8);
        let calls = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            let callers = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        cache
                            .shared("viewer".into(), 60, || {
                                calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                Ok(json!({"id": 42}))
                            })
                            .unwrap()
                    })
                })
                .collect::<Vec<_>>();
            let results = callers
                .into_iter()
                .map(|c| c.join().unwrap())
                .collect::<Vec<_>>();
            assert!(results.iter().all(|v| Arc::ptr_eq(v, &results[0])));
        });
        assert_eq!(calls.into_inner(), 1);
    }
}
