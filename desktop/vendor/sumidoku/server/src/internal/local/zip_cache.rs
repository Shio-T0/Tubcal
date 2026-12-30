//! LRU of open CBZ handles: reopening an archive re-reads the whole central directory, so extracting a chapter page by page would pay that per page.
//! Capacity pinned at 16 (same as kmrs). The cache lock covers only the lookup; each archive has its own lock held
//! while one entry is extracted, so reads of different archives (and archive opens) run in parallel on slow disks.
//! A panic while extracting drops that archive from the cache instead of poisoning every later read.
//! Cached handles are reopened when the file version changes, so atomic replacement cannot leave stale bytes.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub const ZIP_CACHE_CAPACITY: usize = 16;
/// A page. The largest scans have some 50 MB, and a few kilobytes of zip can hold as many gigabytes as somebody likes
pub const PAGE_MAX: u64 = 128 * 1024 * 1024;
/// What's said about a book, and a page of an EPUB, which is a line that names a picture
pub const WORDS_MAX: u64 = 16 * 1024 * 1024;

type Archive = zip::ZipArchive<std::fs::File>;

pub struct ZipCache {
	inner: Mutex<ZipCacheInner>,
}

struct ZipCacheInner {
	archives: HashMap<PathBuf, (Arc<Mutex<Archive>>, FileVersion)>,
	/// Oldest at the front, newest at the back; a hit moves to the back, a full cache evicts the front
	recency: VecDeque<PathBuf>,
}

impl ZipCacheInner {
	fn forget(&mut self, path: &Path) {
		self.archives.remove(path);
		self.recency.retain(|p| p != path);
	}

	fn touch(&mut self, path: &Path) {
		self.recency.retain(|p| p != path);
		self.recency.push_back(path.to_path_buf());
	}
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileVersion {
	modified: Option<std::time::SystemTime>,
	len: u64,
	#[cfg(unix)]
	dev: u64,
	#[cfg(unix)]
	ino: u64,
}

impl FileVersion {
	fn current(path: &Path) -> std::io::Result<Self> {
		let metadata = std::fs::metadata(path)?;
		Ok(Self {
			modified: metadata.modified().ok(),
			len: metadata.len(),
			#[cfg(unix)]
			dev: std::os::unix::fs::MetadataExt::dev(&metadata),
			#[cfg(unix)]
			ino: std::os::unix::fs::MetadataExt::ino(&metadata),
		})
	}
}

impl Default for ZipCache {
	fn default() -> Self {
		Self::new()
	}
}

impl ZipCache {
	pub fn new() -> Self {
		Self {
			inner: Mutex::new(ZipCacheInner {
				archives: HashMap::new(),
				recency: VecDeque::new(),
			}),
		}
	}

	pub fn entry_names(&self, path: &Path) -> std::io::Result<Vec<String>> {
		self.with_archive(path, |archive| {
			archive
				.file_names()
				.map(|name| {
					name.map(|n| n.into_owned())
						.map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
				})
				.collect()
		})
	}

	/// An entry that has no more than `max` bytes
	pub fn read_entry(&self, path: &Path, name: &str, max: u64) -> std::io::Result<Vec<u8>> {
		self.with_archive(path, |archive| {
			let entry = archive
				.by_name(name)
				.map_err(|_| std::io::Error::new(std::io::ErrorKind::NotFound, "zip entry not found"))?;
			let size = entry.size();
			crate::source::read_capped(entry, size, max)
		})
	}

	/// The cache map holds no invariant a panic could break mid-update, so a poisoned lock is still usable
	fn lock(&self) -> MutexGuard<'_, ZipCacheInner> {
		self.inner.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn with_archive<T>(&self, path: &Path, f: impl FnOnce(&mut Archive) -> std::io::Result<T>) -> std::io::Result<T> {
		let handle = self.handle(path)?;
		let mut archive = match handle.lock() {
			Ok(archive) => archive,
			// A panic mid-extraction left this reader in an unknown position: drop it and read through a fresh open
			Err(_) => {
				let mut inner = self.lock();
				if inner.archives.get(path).is_some_and(|(cached, _)| Arc::ptr_eq(cached, &handle)) {
					inner.forget(path);
				}
				drop(inner);
				let fresh = self.handle(path)?;
				let mut archive = fresh.lock().unwrap_or_else(PoisonError::into_inner);
				return f(&mut archive);
			}
		};
		f(&mut archive)
	}

	fn handle(&self, path: &Path) -> std::io::Result<Arc<Mutex<Archive>>> {
		let version = FileVersion::current(path)?;
		{
			let mut inner = self.lock();
			match inner.archives.get(path) {
				Some((archive, cached)) if *cached == version => {
					let archive = archive.clone();
					inner.touch(path);
					return Ok(archive);
				}
				Some(_) => inner.forget(path),
				None => {}
			}
		}
		// Opening reads the central directory: done outside the cache lock so a slow archive blocks no other reads
		let file = std::fs::File::open(path)?;
		let archive = zip::ZipArchive::new(file).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
		let archive = Arc::new(Mutex::new(archive));
		let mut inner = self.lock();
		if !inner.archives.contains_key(path)
			&& inner.archives.len() >= ZIP_CACHE_CAPACITY
			&& let Some(old) = inner.recency.pop_front()
		{
			inner.archives.remove(&old);
		}
		inner.archives.insert(path.to_path_buf(), (archive.clone(), version));
		inner.touch(path);
		Ok(archive)
	}

}
