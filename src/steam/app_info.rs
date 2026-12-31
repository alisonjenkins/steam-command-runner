//! Reads Steam's local cache of app metadata.
//!
//! The format is undocumented. `appcache/appinfo/` holds 256 shards, each laid
//! out as follows, with every number little endian:
//!
//! - a 44 byte header of `u32`s: magic, universe, shard number, shard count,
//!   app count, index size, string count, string table size, data size, and two
//!   unknown
//! - the index: 80 bytes per app, starting with app id, data offset and size
//! - the string table: NUL terminated key names
//! - the data: per app a 20 byte hash, then a binary VDF map whose keys are
//!   indexes into the string table
//!
//! Which shard holds an app is not known, so every index is searched.

use super::userdata::get_steam_root;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use thiserror::Error;

const CACHE: &str = "appcache/appinfo";
const MAGIC: u32 = 0x0756_442A;
const HEADER_SIZE: usize = 44;
const INDEX_ENTRY_SIZE: usize = 80;
const HASH_SIZE: usize = 20;
/// Steam nests about six deep; the cap keeps a corrupt file off the stack limit.
const MAX_DEPTH: usize = 32;

#[derive(Debug, Error)]
pub enum AppInfoError {
    #[error("no Steam installation found")]
    NoSteam,
    #[error("could not read {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("could not parse {path}: {reason}")]
    Parse { path: PathBuf, reason: String },
    #[error("app {app_id} is not in {path}")]
    Missing { app_id: u32, path: PathBuf },
}

/// The parts of an app's metadata that say how it uses VR.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppInfo {
    pub vr_only: bool,
    pub launch: Vec<LaunchEntry>,
}

/// One of the ways Steam can start the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchEntry {
    pub executable: String,
    pub arguments: String,
    pub kind: LaunchKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchKind {
    /// SteamVR or OpenXR.
    Vr,
    /// Another vendor's VR runtime, such as Oculus.
    OtherVr,
    /// Anything not labelled as VR.
    Unlabelled,
}

/// What Steam has cached about an app.
pub fn app_info(app_id: u32) -> Result<AppInfo, AppInfoError> {
    let root = get_steam_root().ok_or(AppInfoError::NoSteam)?;
    find(&root.join(CACHE), app_id)
}

/// A shard that cannot be read only matters if no other shard has the app.
fn find(cache: &Path, app_id: u32) -> Result<AppInfo, AppInfoError> {
    let unreadable = |source| AppInfoError::Read {
        path: cache.to_path_buf(),
        source,
    };
    let mut first_error = None;
    for entry in fs::read_dir(cache).map_err(unreadable)? {
        let path = entry.map_err(unreadable)?.path();
        if path.extension().is_none_or(|e| e != "vdf") {
            continue;
        }
        match read_from_shard(&path, app_id) {
            Ok(Some(info)) => return Ok(info),
            Ok(None) => {}
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    Err(first_error.unwrap_or_else(|| AppInfoError::Missing {
        app_id,
        path: cache.to_path_buf(),
    }))
}

fn read_from_shard(path: &Path, app_id: u32) -> Result<Option<AppInfo>, AppInfoError> {
    let read_error = |source| AppInfoError::Read {
        path: path.to_path_buf(),
        source,
    };
    let parse_error = |reason| AppInfoError::Parse {
        path: path.to_path_buf(),
        reason,
    };
    let file = File::open(path).map_err(read_error)?;
    let read = |offset: usize, size: usize| {
        let mut bytes = vec![0; size];
        file.read_exact_at(&mut bytes, offset as u64)
            .map(|()| bytes)
            .map_err(read_error)
    };

    let file_size = file.metadata().map_err(read_error)?.len();
    let header = read(0, HEADER_SIZE)?;
    let layout = Layout::parse(&header, file_size).map_err(parse_error)?;

    let index = read(HEADER_SIZE, layout.index)?;
    let Some((offset, size)) = locate(&index, app_id) else {
        return Ok(None);
    };
    if offset.checked_add(size).is_none_or(|end| end > layout.data) {
        return Err(parse_error(format!("app {app_id} lies outside the data")));
    }

    let strings_at = HEADER_SIZE + layout.index;
    let strings = read(strings_at, layout.strings)?;
    let record = read(strings_at + layout.strings + offset, size)?;
    parse_record(&record, &strings)
        .map(|value| Some(AppInfo::from(&value)))
        .map_err(|reason| parse_error(format!("app {app_id}: {reason}")))
}

/// Section sizes, checked against the file so that reads are bounded by it.
struct Layout {
    index: usize,
    strings: usize,
    data: usize,
}

impl Layout {
    fn parse(header: &[u8], file_size: u64) -> Result<Self, String> {
        let field =
            |n: usize| u32_at(header, n * 4).ok_or_else(|| "the header is cut short".to_string());
        let magic = field(0)?;
        if magic != MAGIC {
            return Err(format!("unknown format {magic:#010x}"));
        }
        let (apps, index, strings, data) = (field(4)?, field(5)?, field(7)?, field(8)?);
        if u64::from(apps) * INDEX_ENTRY_SIZE as u64 != u64::from(index) {
            return Err(format!("{apps} apps do not fit an index of {index} bytes"));
        }
        let expected = HEADER_SIZE as u64 + u64::from(index) + u64::from(strings) + u64::from(data);
        if expected != file_size {
            return Err(format!("expected {expected} bytes, found {file_size}"));
        }
        Ok(Self {
            index: index as usize,
            strings: strings as usize,
            data: data as usize,
        })
    }
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let bytes = bytes.get(offset..)?.first_chunk()?;
    Some(u32::from_le_bytes(*bytes))
}

fn locate(index: &[u8], app_id: u32) -> Option<(usize, usize)> {
    let entry = index
        .chunks_exact(INDEX_ENTRY_SIZE)
        .find(|entry| u32_at(entry, 0) == Some(app_id))?;
    Some((u32_at(entry, 4)? as usize, u32_at(entry, 8)? as usize))
}

#[derive(Debug)]
enum Value {
    Map(Vec<(String, Value)>),
    Text(String),
    Number(u64),
}

impl Value {
    fn get(&self, key: &str) -> Option<&Value> {
        self.children()
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .map(|(_, value)| value)
    }

    fn children(&self) -> &[(String, Value)] {
        match self {
            Value::Map(children) => children,
            _ => &[],
        }
    }

    fn text(&self, key: &str) -> &str {
        match self.get(key) {
            Some(Value::Text(text)) => text,
            _ => "",
        }
    }

    /// Steam stores the same flag as a number for some apps and text for others.
    fn flag(&self, key: &str) -> bool {
        match self.get(key) {
            Some(Value::Number(number)) => *number == 1,
            Some(Value::Text(text)) => text == "1",
            _ => false,
        }
    }
}

impl From<&Value> for AppInfo {
    fn from(root: &Value) -> Self {
        let app = root.get("appinfo").unwrap_or(root);
        let launch = app
            .get("config")
            .and_then(|config| config.get("launch"))
            .map(Value::children)
            .unwrap_or_default();
        Self {
            vr_only: app
                .get("common")
                .is_some_and(|common| common.flag("onlyvrsupport")),
            launch: launch
                .iter()
                .map(|(_, entry)| LaunchEntry {
                    executable: entry.text("executable").to_string(),
                    arguments: entry.text("arguments").to_string(),
                    kind: match entry.text("type") {
                        "vr" | "openxr" => LaunchKind::Vr,
                        "othervr" => LaunchKind::OtherVr,
                        _ => LaunchKind::Unlabelled,
                    },
                })
                .collect(),
        }
    }
}

fn parse_record(record: &[u8], strings: &[u8]) -> Result<Value, String> {
    let keys: Vec<&[u8]> = strings.split(|byte| *byte == 0).collect();
    let mut reader = Reader {
        rest: record.get(HASH_SIZE..).ok_or(CUT_SHORT)?,
        keys: &keys,
    };
    let root = reader.map(0)?;
    if !reader.rest.is_empty() {
        return Err(format!("{} bytes left over", reader.rest.len()));
    }
    Ok(root)
}

const CUT_SHORT: &str = "the record is cut short";

struct Reader<'a> {
    rest: &'a [u8],
    keys: &'a [&'a [u8]],
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let (taken, rest) = self.rest.split_first_chunk().ok_or(CUT_SHORT)?;
        self.rest = rest;
        Ok(*taken)
    }

    fn text(&mut self) -> Result<String, String> {
        let end = self.rest.iter().position(|b| *b == 0).ok_or(CUT_SHORT)?;
        let text = String::from_utf8_lossy(&self.rest[..end]).into_owned();
        self.rest = &self.rest[end + 1..];
        Ok(text)
    }

    fn map(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err(format!("nested more than {MAX_DEPTH} deep"));
        }
        let mut children = Vec::new();
        loop {
            let [kind] = self.take()?;
            if kind == 8 {
                return Ok(Value::Map(children));
            }
            let index = u32::from_le_bytes(self.take()?);
            let key = self
                .keys
                .get(index as usize)
                .map(|key| String::from_utf8_lossy(key).into_owned())
                .ok_or_else(|| format!("no key {index} in the string table"))?;
            let value = match kind {
                0 => self.map(depth + 1)?,
                1 => Value::Text(self.text()?),
                2 => Value::Number(u32::from_le_bytes(self.take()?).into()),
                7 => Value::Number(u64::from_le_bytes(self.take()?)),
                _ => return Err(format!("unknown value type {kind} for {key}")),
            };
            children.push((key, value));
        }
    }
}

#[cfg(test)]
#[path = "../../tests/support/app_info_shard.rs"]
mod app_info_shard;

#[cfg(test)]
mod tests {
    use super::app_info_shard::{shard, Node};
    use super::*;
    use tempfile::TempDir;

    fn vr_flag(value: Node) -> Node {
        Node::Map(vec![("common", Node::Map(vec![("onlyvrsupport", value)]))])
    }

    fn cache(shards: &[(&str, Vec<u8>)]) -> TempDir {
        let dir = TempDir::new().unwrap();
        for (name, bytes) in shards {
            fs::write(dir.path().join(name), bytes).unwrap();
        }
        dir
    }

    fn find_in(bytes: Vec<u8>, app_id: u32) -> Result<AppInfo, AppInfoError> {
        find(cache(&[("appinfo_00.vdf", bytes)]).path(), app_id)
    }

    #[test]
    fn finds_an_app_in_any_shard() {
        let dir = cache(&[
            ("appinfo_00.vdf", shard(vec![(1, vr_flag(Node::Number(0)))])),
            (
                "appinfo_01.vdf",
                shard(vec![
                    (2, vr_flag(Node::Number(0))),
                    (3, vr_flag(Node::Number(1))),
                ]),
            ),
        ]);
        assert!(!find(dir.path(), 1).unwrap().vr_only);
        assert!(!find(dir.path(), 2).unwrap().vr_only);
        assert!(find(dir.path(), 3).unwrap().vr_only);
    }

    #[test]
    fn the_vr_flag_may_be_text() {
        let vr_only = |value| {
            find_in(shard(vec![(1, vr_flag(value))]), 1)
                .unwrap()
                .vr_only
        };
        assert!(vr_only(Node::Text("1")));
        assert!(!vr_only(Node::Text("0")));
    }

    #[test]
    fn reads_launch_entries_with_their_kind() {
        let entry = |executable, arguments, kind| {
            let mut fields = vec![("Executable", Node::Text(executable))];
            fields.extend(arguments);
            fields.extend(kind);
            Node::Map(fields)
        };
        let arguments = |text| Some(("arguments", Node::Text(text)));
        let kind = |text| Some(("type", Node::Text(text)));
        let launch = Node::Map(vec![
            ("0", entry("a.exe", None, None)),
            ("1", entry("b.exe", arguments("-vr"), kind("vr"))),
            ("2", entry("c.exe", None, kind("openxr"))),
            ("3", entry("d.exe", None, kind("othervr"))),
        ]);
        let info = Node::Map(vec![("config", Node::Map(vec![("launch", launch)]))]);

        let expected = [
            ("a.exe", "", LaunchKind::Unlabelled),
            ("b.exe", "-vr", LaunchKind::Vr),
            ("c.exe", "", LaunchKind::Vr),
            ("d.exe", "", LaunchKind::OtherVr),
        ]
        .map(|(executable, arguments, kind)| LaunchEntry {
            executable: executable.to_string(),
            arguments: arguments.to_string(),
            kind,
        });
        assert_eq!(find_in(shard(vec![(1, info)]), 1).unwrap().launch, expected);
    }

    #[test]
    fn a_missing_app_and_a_missing_cache_are_told_apart() {
        let missing = find_in(shard(vec![(1, vr_flag(Node::Number(1)))]), 2).unwrap_err();
        assert!(matches!(missing, AppInfoError::Missing { app_id: 2, .. }));
        let unread = find(Path::new("/nonexistent/appinfo"), 1).unwrap_err();
        assert!(matches!(unread, AppInfoError::Read { .. }));
        assert!(unread.to_string().contains("/nonexistent/appinfo"));
    }

    #[test]
    fn a_broken_shard_does_not_hide_an_app_in_another() {
        let good = shard(vec![(1, vr_flag(Node::Number(1)))]);
        let dir = cache(&[
            ("appinfo_00.vdf", vec![0xFF; 100]),
            ("appinfo_01.vdf", good),
        ]);
        assert!(find(dir.path(), 1).unwrap().vr_only);
        let error = find(dir.path(), 2).unwrap_err().to_string();
        assert!(error.contains("appinfo_00.vdf"), "{error}");
        assert!(error.contains("unknown format 0xffffffff"), "{error}");
    }

    #[test]
    fn a_shard_cut_anywhere_is_an_error() {
        let whole = shard(vec![(1, vr_flag(Node::Number(1)))]);
        for size in 0..whole.len() {
            assert!(find_in(whole[..size].to_vec(), 1).is_err(), "{size} bytes");
        }
    }

    #[test]
    fn no_single_corrupt_byte_causes_a_panic() {
        let whole = shard(vec![(1, vr_flag(Node::Text("1")))]);
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("appinfo_00.vdf");
        for position in 0..whole.len() {
            for value in [0x00, 0x08, 0x7F, 0xFF] {
                let mut bytes = whole.clone();
                bytes[position] = value;
                fs::write(&path, bytes).unwrap();
                let _ = find(dir.path(), 1);
            }
        }
    }

    #[test]
    fn malformed_records_say_what_is_wrong() {
        let record = |body: &[u8]| [&[0; HASH_SIZE], body].concat();
        let nested = [[0, 0, 0, 0, 0]; MAX_DEPTH + 2].concat();
        let cases: [(&[u8], &str); 5] = [
            (&[8, 8], "1 bytes left over"),
            (&[1, 9, 0, 0, 0, 0, 8], "no key 9"),
            (&[5, 0, 0, 0, 0, 8], "unknown value type 5 for key"),
            (&[2, 0, 0, 0, 0, 1], "cut short"),
            (&nested, "nested more than"),
        ];
        for (body, reason) in cases {
            let error = parse_record(&record(body), b"key\0").unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
    }
}
