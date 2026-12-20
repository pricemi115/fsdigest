// SPDX-License-Identifier: MIT OR Apache-2.0

//! Builds the fixture trees that git cannot store.
//!
//! The format and the generator rule are described in
//! `sources/fixtures/README.md`; the Node golden tool reads the same manifest.

use std::fs;
use std::path::{Component, Path, PathBuf};

/// One step of the manifest.
#[derive(Debug, PartialEq, Eq)]
pub enum Op {
    /// Create a folder.
    Dir(PathBuf),
    /// Create a file with these bytes.
    File(PathBuf, Vec<u8>),
    /// Create a symlink at the path pointing at the target text.
    Symlink(PathBuf, String),
    /// Set Unix permission bits, after everything else exists.
    Chmod(PathBuf, u32),
}

/// Generates the bytes of a `gen` file.
///
/// The state starts at `seed`; each step sets `x = x * 1664525 + 1013904223`
/// modulo 2^32 and emits `x >> 24`.
///
/// # Arguments
/// * `size` (`usize`): number of bytes.
/// * `seed` (`u32`): the starting state.
///
/// # Returns
/// `Vec<u8>`: `size` bytes.
pub fn lcg_bytes(size: usize, seed: u32) -> Vec<u8> {
    let mut x = seed;
    (0..size)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect()
}

/// Checks that a manifest path stays inside the destination.
///
/// # Arguments
/// * `text` (`&str`): the path as written.
/// * `line` (`usize`): the 1-based line number, for messages.
///
/// # Returns
/// `Result<PathBuf, String>`: the path.
///
/// # Errors
/// A message if the path is empty, absolute or contains `..`.
fn check_path(text: &str, line: usize) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    let safe = !text.is_empty() && path.components().all(|c| matches!(c, Component::Normal(_)));
    if safe {
        Ok(path)
    } else {
        Err(format!("manifest line {line}: unsafe path '{text}'"))
    }
}

/// Decodes the `\n` and `\\` escapes of `text` content.
///
/// # Arguments
/// * `text` (`&str`): the content as written.
/// * `line` (`usize`): the 1-based line number, for messages.
///
/// # Returns
/// `Result<Vec<u8>, String>`: the decoded UTF-8 bytes.
///
/// # Errors
/// A message for any other backslash sequence.
fn unescape(text: &str, line: usize) -> Result<Vec<u8>, String> {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            other => {
                return Err(format!(
                    "manifest line {line}: unsupported escape \\{}",
                    other.unwrap_or(' ')
                ));
            }
        }
    }
    Ok(out.into_bytes())
}

/// Parses manifest text.
///
/// # Arguments
/// * `text` (`&str`): the whole manifest.
///
/// # Returns
/// `Result<Vec<Op>, String>`: the operations in file order.
///
/// # Errors
/// A message naming the first malformed line.
pub fn parse(text: &str) -> Result<Vec<Op>, String> {
    let mut ops = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = || format!("manifest line {number}: cannot parse \"{line}\"");
        let mut parts = line.splitn(3, ' ');
        let kind = parts.next().unwrap_or_default();
        let path = check_path(parts.next().unwrap_or_default(), number)?;
        let tail = parts.next();
        let op = match (kind, tail) {
            ("dir", None) => Op::Dir(path),
            ("file", Some(rest)) => {
                if let Some(content) = rest.strip_prefix("text ") {
                    Op::File(path, unescape(content, number)?)
                } else if rest == "text" {
                    Op::File(path, Vec::new())
                } else if let Some(numbers) = rest.strip_prefix("gen ") {
                    let (size, seed) = numbers.split_once(' ').ok_or_else(bad)?;
                    let size = size.parse::<usize>().map_err(|_| bad())?;
                    let seed = seed.parse::<u32>().map_err(|_| bad())?;
                    Op::File(path, lcg_bytes(size, seed))
                } else {
                    return Err(bad());
                }
            }
            ("symlink", Some(target)) if !target.is_empty() && !target.contains(' ') => {
                Op::Symlink(path, target.to_string())
            }
            ("chmod", Some(mode)) if (3..=4).contains(&mode.len()) => {
                Op::Chmod(path, u32::from_str_radix(mode, 8).map_err(|_| bad())?)
            }
            _ => return Err(bad()),
        };
        ops.push(op);
    }
    Ok(ops)
}

/// Creates the described trees under a destination folder.
///
/// Folders, files and links are created in order; permission changes run last.
/// Symlinks and permission bits need Unix; elsewhere those steps are skipped.
///
/// # Arguments
/// * `ops` (`&[Op]`): the operations.
/// * `destination` (`&Path`): an existing folder to build in.
///
/// # Returns
/// `std::io::Result<()>`: `Ok` when everything was created.
///
/// # Errors
/// The first file system error.
pub fn build(ops: &[Op], destination: &Path) -> std::io::Result<()> {
    for op in ops {
        match op {
            Op::Dir(path) => fs::create_dir_all(destination.join(path))?,
            Op::File(path, bytes) => {
                let full = destination.join(path);
                if let Some(parent) = full.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(full, bytes)?;
            }
            Op::Symlink(path, target) => {
                let full = destination.join(path);
                if let Some(parent) = full.parent() {
                    fs::create_dir_all(parent)?;
                }
                #[cfg(unix)]
                std::os::unix::fs::symlink(target, full)?;
                #[cfg(not(unix))]
                let _ = (target, full);
            }
            Op::Chmod(..) => {}
        }
    }
    #[cfg(unix)]
    for op in ops {
        if let Op::Chmod(path, mode) = op {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(destination.join(path), fs::Permissions::from_mode(*mode))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The generator's first byte for seed 1 is 60, worked out by hand:
    /// (1 * 1664525 + 1013904223) >> 24 = 1015568748 >> 24 = 60.
    #[test]
    fn lcg_first_byte_for_seed_one() {
        assert_eq!(lcg_bytes(1, 1), [60]);
        assert_eq!(lcg_bytes(0, 1), Vec::<u8>::new());
        assert_eq!(lcg_bytes(1000, 7), lcg_bytes(1000, 7));
        assert_ne!(lcg_bytes(1000, 7), lcg_bytes(1000, 8));
    }

    /// Every operation kind parses, with escapes and spaces in text.
    #[test]
    fn parses_every_operation() {
        let ops = parse("# note\n\ndir a/b\nfile f.txt text one\\ntwo\\\\ x  y\nfile g gen 3 1\nsymlink l f.txt\nchmod f.txt 640\n").unwrap();
        assert_eq!(ops[0], Op::Dir("a/b".into()));
        assert_eq!(
            ops[1],
            Op::File("f.txt".into(), b"one\ntwo\\ x  y".to_vec())
        );
        assert_eq!(ops[2], Op::File("g".into(), lcg_bytes(3, 1)));
        assert_eq!(ops[3], Op::Symlink("l".into(), "f.txt".into()));
        assert_eq!(ops[4], Op::Chmod("f.txt".into(), 0o640));
    }

    /// Malformed lines and unsafe paths are rejected.
    #[test]
    fn rejects_bad_lines() {
        for bad in [
            "bogus x",
            "dir ../up",
            "dir /abs",
            "file x text a\\q",
            "file x gen 1",
            "chmod x 999",
            "symlink only",
            "dir a b",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should fail");
        }
        assert!(parse("dir ok\nbogus x").unwrap_err().contains("line 2"));
    }

    /// The real manifest parses.
    #[test]
    fn the_committed_manifest_parses() {
        let text = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/test-trees.manifest"),
        )
        .unwrap();
        assert!(parse(&text).unwrap().len() > 20);
    }
}
