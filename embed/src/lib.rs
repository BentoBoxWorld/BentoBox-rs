//! Folders of files built into the plugin, compressed.
//!
//! The locale files alone come to several megabytes, more than a plugin may weigh on
//! Pumpkin's marketplace. A crate's build script packs each folder into one deflated
//! file with [`pack`], [`embed!`] builds it in, and it is unpacked the first time it is
//! read.
//!
//! This is a crate of its own because build scripts use it as well as the plugin.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// Packs every file under `dir` (relative to the crate) into `OUT_DIR/<name>.pack`, where
/// `name` is the folder's path with `/` as `_`. For build scripts.
pub fn pack(dir: &str) {
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR")).join(dir);
    println!("cargo::rerun-if-changed={}", root.display());
    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    files.sort();
    let mut raw = Vec::new();
    for (path, contents) in files {
        raw.extend_from_slice(&(path.len() as u32).to_le_bytes());
        raw.extend_from_slice(path.as_bytes());
        raw.extend_from_slice(&(contents.len() as u32).to_le_bytes());
        raw.extend_from_slice(&contents);
    }
    let packed = miniz_oxide::deflate::compress_to_vec(&raw, 10);
    let out = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join(format!("{}.pack", dir.replace('/', "_")));
    std::fs::write(out, packed).expect("writing the packed folder");
}

fn collect(root: &Path, dir: &Path, files: &mut Vec<(String, Vec<u8>)>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("reading {}: {e}", dir.display())) {
        let path = entry.expect("a folder entry").path();
        println!("cargo::rerun-if-changed={}", path.display());
        if path.is_dir() {
            collect(root, &path, files);
        } else {
            let name = path.strip_prefix(root).expect("under the folder").to_string_lossy().replace('\\', "/");
            files.push((name, std::fs::read(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))));
        }
    }
}

/// A folder [`pack`]ed by the build script, as a `static`:
/// `static LOCALES: Folder = embed!("locales");`
#[macro_export]
macro_rules! embed {
    ($dir:literal) => {
        $crate::Folder::new(include_bytes!(concat!(env!("OUT_DIR"), "/", $dir, ".pack")))
    };
}

/// A built-in folder, unpacked when first read.
pub struct Folder {
    packed: &'static [u8],
}

/// One file of a [`Folder`].
pub struct File {
    path: PathBuf,
    contents: Vec<u8>,
}

impl Folder {
    #[doc(hidden)]
    pub const fn new(packed: &'static [u8]) -> Self {
        Self { packed }
    }

    /// Every file, in subfolders too, by path within the folder.
    pub fn files(&'static self) -> impl Iterator<Item = &'static File> {
        unpacked(self).iter()
    }
}

impl File {
    /// Where the file is, within its folder.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn contents(&self) -> &[u8] {
        &self.contents
    }

    /// The contents, if they are text.
    pub fn contents_utf8(&self) -> Option<&str> {
        std::str::from_utf8(&self.contents).ok()
    }
}

/// The files of a folder, unpacked once and kept for as long as the plugin runs.
fn unpacked(folder: &'static Folder) -> &'static [File] {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static UNPACKED: LazyLock<Mutex<HashMap<usize, &'static [File]>>> = LazyLock::new(Default::default);
    let key = folder.packed.as_ptr() as usize;
    let mut unpacked = UNPACKED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    unpacked.entry(key).or_insert_with(|| Box::leak(unpack(folder.packed).into_boxed_slice()))
}

fn unpack(packed: &[u8]) -> Vec<File> {
    let raw = miniz_oxide::inflate::decompress_to_vec(packed).expect("a built-in folder is packed right");
    fn take<'a>(raw: &'a [u8], at: &mut usize, len: usize) -> &'a [u8] {
        *at += len;
        &raw[*at - len..*at]
    }
    let length = |at: &mut usize| u32::from_le_bytes(take(&raw, at, 4).try_into().unwrap()) as usize;
    let (mut files, mut at) = (Vec::new(), 0);
    while at < raw.len() {
        let len = length(&mut at);
        let path = PathBuf::from(String::from_utf8_lossy(take(&raw, &mut at, len)).into_owned());
        let len = length(&mut at);
        files.push(File { path, contents: take(&raw, &mut at, len).to_vec() });
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_and_unpacks() {
        let mut raw = Vec::new();
        for (path, contents) in [("en-US.yml", "a: b\n"), ("phases/1.yml", "")] {
            raw.extend_from_slice(&(path.len() as u32).to_le_bytes());
            raw.extend_from_slice(path.as_bytes());
            raw.extend_from_slice(&(contents.len() as u32).to_le_bytes());
            raw.extend_from_slice(contents.as_bytes());
        }
        let files = unpack(&miniz_oxide::deflate::compress_to_vec(&raw, 10));
        let got: Vec<_> = files.iter().map(|f| (f.path().to_str().unwrap(), f.contents_utf8().unwrap())).collect();
        assert_eq!(got, [("en-US.yml", "a: b\n"), ("phases/1.yml", "")]);
    }
}
