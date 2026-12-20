// SPDX-License-Identifier: MIT OR Apache-2.0

//! Streaming file hashing.

use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::path::Path;

use crate::algorithm::Algorithm;
use crate::digest::Digest;

/// Size of the read buffer, in bytes. A file is hashed in chunks of this size,
/// so memory use does not depend on the file's size.
pub(crate) const BUFFER_SIZE: usize = 256 * 1024;

/// Hashes one file's bytes.
///
/// The caller supplies the buffer as `&mut [u8]`, an exclusive borrow. While
/// this function runs nobody else can touch the buffer, and when it returns
/// the borrow ends, so the caller can pass the same buffer to the next file
/// without allocating again.
///
/// # Arguments
/// * `path` (`&Path`): the file to read.
/// * `algorithm` (`Algorithm`): the algorithm to hash with.
/// * `buffer` (`&mut [u8]`): scratch space for reads; any non-empty slice works.
///
/// # Returns
/// `io::Result<Digest>`: the digest of the file's whole content, which for an
/// empty file is the hash of no bytes.
///
/// # Errors
/// Any error from opening or reading the file. Interrupted reads are retried.
pub(crate) fn hash_file(
    path: &Path,
    algorithm: Algorithm,
    buffer: &mut [u8],
) -> io::Result<Digest> {
    let mut file = File::open(path)?;
    let mut hasher = algorithm.hasher();
    loop {
        let count = match file.read(buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hasher.update(&buffer[..count]);
    }
    Ok(Digest::from_bytes(&hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// The digest of the empty string for SHA-256.
    const EMPTY_SHA256: &str = "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855";

    /// Hashes `bytes` in one call, as the reference answer.
    ///
    /// # Arguments
    /// * `algorithm` (`Algorithm`): the algorithm to use.
    /// * `bytes` (`&[u8]`): the whole input.
    ///
    /// # Returns
    /// `Digest`: the digest of `bytes`.
    fn whole(algorithm: Algorithm, bytes: &[u8]) -> Digest {
        let mut hasher = algorithm.hasher();
        hasher.update(bytes);
        Digest::from_bytes(&hasher.finalize())
    }

    /// An empty file hashes as the empty string.
    #[test]
    fn empty_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty");
        fs::write(&path, b"").unwrap();
        let mut buffer = vec![0u8; BUFFER_SIZE];
        let digest = hash_file(&path, Algorithm::Sha256, &mut buffer).unwrap();
        assert_eq!(digest.as_str(), EMPTY_SHA256);
    }

    /// A file several buffers long, ending mid-buffer, equals one-shot hashing,
    /// for every algorithm and for a buffer far smaller than the file.
    #[test]
    fn multi_buffer_file_matches_one_shot_hash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big");
        let bytes: Vec<u8> = (0..(BUFFER_SIZE * 2 + 12_345))
            .map(|i| (i % 251) as u8)
            .collect();
        fs::write(&path, &bytes).unwrap();
        for algorithm in Algorithm::ALL {
            let mut buffer = vec![0u8; BUFFER_SIZE];
            assert_eq!(
                hash_file(&path, algorithm, &mut buffer).unwrap(),
                whole(algorithm, &bytes)
            );
            let mut small = [0u8; 7];
            assert_eq!(
                hash_file(&path, algorithm, &mut small).unwrap(),
                whole(algorithm, &bytes)
            );
        }
    }

    /// A missing file is an error, not a digest.
    #[test]
    fn missing_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let mut buffer = vec![0u8; 16];
        let error = hash_file(&dir.path().join("nope"), Algorithm::Md5, &mut buffer).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
    }
}
