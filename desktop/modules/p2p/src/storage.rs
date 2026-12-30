//! Map only pieces covering the video and small subtitles into one anonymous
//! file. Torrent names never become filesystem paths.
use crate::torrent::Because;
use anyhow::{Context, Result, ensure};
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{ManagedTorrentShared, TorrentMetadata};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const RESERVE: u64 = 128 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct VideoStorage {
    pub dir: PathBuf,
    pub selected: Vec<usize>,
}

impl StorageFactory for VideoStorage {
    type Storage = Pieces;

    fn create(&self, _: &ManagedTorrentShared, meta: &TorrentMetadata) -> Result<Pieces> {
        let piece = u64::from(meta.info.info().piece_length);
        // Pack disjoint ranges together, sharing pieces at file boundaries.
        // This avoids allocating a sparse file the size of the whole torrent.
        let mut spans: Vec<(u64, u64, u64)> = Vec::new();
        let mut size = 0;
        for &idx in &self.selected {
            let file = meta.file_infos.get(idx).context("Missing film file")?;
            let start = file.offset_in_torrent / piece * piece;
            let end = (file.offset_in_torrent + file.len).div_ceil(piece) * piece;
            if let Some((_, tail, _)) = spans.last_mut().filter(|(_, tail, _)| start <= *tail) {
                size += end.saturating_sub(*tail);
                *tail = end.max(*tail);
            } else {
                spans.push((start, end, size));
                size += end - start;
            }
        }
        let (free, needs) = (fs4::available_space(&self.dir)?, size + RESERVE);
        ensure!(
            free >= needs,
            Because(format!(
                "This needs {:.1} GB of disk space, and there's {:.1} GB free. Try a smaller stream.",
                needs as f64 / 1e9,
                free as f64 / 1e9
            ))
        );
        Ok(Pieces {
            dir: self.dir.clone(),
            files: meta
                .file_infos
                .iter()
                .map(|f| (f.offset_in_torrent, f.len))
                .collect(),
            spans,
            data: Mutex::new(Some((tempfile::tempfile_in(&self.dir)?, 0))),
        })
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

pub(super) struct Pieces {
    dir: PathBuf,
    files: Vec<(u64, u64)>,
    spans: Vec<(u64, u64, u64)>,
    data: Mutex<Option<(File, usize)>>,
}

impl Pieces {
    fn position(&self, id: usize, offset: u64, size: usize) -> Result<SeekFrom> {
        let &(base, len) = self.files.get(id).context("Unknown torrent file")?;
        let end = offset.checked_add(size as u64).context("Invalid offset")?;
        ensure!(end <= len, "Outside file");
        let &(start, _, dest) = self
            .spans
            .iter()
            .find(|&&(start, limit, _)| base + offset >= start && base + end <= limit)
            .context("Outside film pieces")?;
        Ok(SeekFrom::Start(dest + (base + offset - start)))
    }
}

impl TorrentStorage for Pieces {
    fn init(&mut self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> Result<()> {
        Ok(())
    }

    fn pread_exact(&self, id: usize, offset: u64, buf: &mut [u8]) -> Result<()> {
        let mut data = self.data.lock().unwrap();
        let (file, _) = data.as_mut().context("Storage closed")?;
        file.seek(self.position(id, offset, buf.len())?)?;
        Ok(file.read_exact(buf)?)
    }

    fn pwrite_all(&self, id: usize, offset: u64, buf: &[u8]) -> Result<()> {
        let mut data = self.data.lock().unwrap();
        let (file, written) = data.as_mut().context("Storage closed")?;
        if *written >= 16 * 1024 * 1024 {
            ensure!(
                fs4::available_space(&self.dir)? >= RESERVE,
                "Low disk space"
            );
            *written = 0;
        }
        file.seek(self.position(id, offset, buf.len())?)?;
        file.write_all(buf)?;
        *written += buf.len();
        Ok(())
    }

    // The file grows as pieces arrive and is deleted when its handle closes.
    fn ensure_file_length(&self, _: usize, _: u64) -> Result<()> {
        Ok(())
    }
    fn remove_file(&self, _: usize, _: &Path) -> Result<()> {
        Ok(())
    }
    fn remove_directory_if_empty(&self, _: &Path) -> Result<()> {
        Ok(())
    }

    fn take(&self) -> Result<Box<dyn TorrentStorage>> {
        Ok(Box::new(Self {
            dir: self.dir.clone(),
            files: self.files.clone(),
            spans: self.spans.clone(),
            data: Mutex::new(self.data.lock().unwrap().take()),
        }))
    }
}
