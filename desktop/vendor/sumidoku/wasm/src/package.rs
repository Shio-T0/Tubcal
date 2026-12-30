//! Reading .aix packages (zip): the Aidoku packing convention fixes a `Payload/` prefix
//! (aidoku-cli internal/build)

use std::io::{Read, Seek};
use std::path::Path;

pub const MANIFEST_ENTRY: &str = "Payload/source.json";
pub const WASM_ENTRY: &str = "Payload/main.wasm";
pub const SETTINGS_ENTRY: &str = "Payload/settings.json";

/// Decompression cap for a single entry: real package wasms are under 1 MiB, so 64 MiB leaves ample headroom; guards against zip bombs
pub const WASM_PAYLOAD_MAX: u64 = 64 * 1024 * 1024;
/// Cap for JSON metadata like the manifest / settings
pub const JSON_ENTRY_MAX: u64 = 1024 * 1024;

/// Errors are bare Strings: callers (wasm-side build, server-side scan) each wrap them in their own error type
pub fn read_zip_entry<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
    max: u64,
) -> std::result::Result<Vec<u8>, String> {
    let entry = archive
        .by_name(name)
        .map_err(|_| format!("missing {name}"))?;
    if entry.size() > max {
        return Err(format!("{name} exceeds {max} bytes"));
    }
    let mut out = Vec::new();
    // The central directory's uncompressed size may lie; take is the backstop
    entry
        .take(max + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("read {name}: {e}"))?;
    if out.len() as u64 > max {
        return Err(format!("{name} exceeds {max} bytes"));
    }
    Ok(out)
}

/// The program inside the package
pub fn read_wasm_payload(path: &Path) -> crate::Result<Vec<u8>> {
    use crate::Error;
    let file = std::fs::File::open(path)
        .map_err(|e| Error::Instance(format!("read wasm {}: {e}", path.display())))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| Error::Instance(format!("invalid archive {}: {e}", path.display())))?;
    read_zip_entry(&mut archive, WASM_ENTRY, WASM_PAYLOAD_MAX).map_err(Error::Instance)
}
