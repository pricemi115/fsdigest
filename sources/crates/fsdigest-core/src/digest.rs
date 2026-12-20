// SPDX-License-Identifier: MIT OR Apache-2.0

//! Digest values and the legacy rule for combining them.

use std::fmt;

use crate::algorithm::Algorithm;

/// A digest as uppercase hexadecimal text, the form v1 prints and combines.
///
/// The combine rule hashes the hex *text* of child digests, so keeping the
/// text, not the raw bytes, is what the rule needs.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Digest(String);

impl Digest {
    /// Encodes raw hash output as uppercase hex.
    ///
    /// # Arguments
    /// * `bytes` (`&[u8]`): the hasher's output.
    ///
    /// # Returns
    /// `Digest`: two uppercase hex characters per byte.
    pub(crate) fn from_bytes(bytes: &[u8]) -> Digest {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut text = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            text.push(HEX[usize::from(byte >> 4)] as char);
            text.push(HEX[usize::from(byte & 0x0F)] as char);
        }
        Digest(text)
    }

    /// Returns the digest text.
    ///
    /// # Returns
    /// `&str`: uppercase hex, borrowed from this digest.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Digest {
    /// Writes the uppercase hex text.
    ///
    /// # Arguments
    /// * `f` (`&mut fmt::Formatter`): the destination.
    ///
    /// # Returns
    /// `fmt::Result`: `Ok` unless the destination fails.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Combines child digests into a folder or batch digest (the legacy rule).
///
/// Children without a digest are dropped. The rest are sorted as text, byte by
/// byte. With none left there is no digest; with one it passes through
/// unchanged; with two or more the result is the hash of the sorted digests
/// written one after another with nothing between them.
///
/// The children arrive as `&Digest` borrows, so combining never copies them
/// until the single-child case needs an owned result.
///
/// # Arguments
/// * `algorithm` (`Algorithm`): the algorithm that hashes the concatenation.
/// * `children` (`impl IntoIterator<Item = Option<&Digest>>`): one entry per
///   child, `None` for a child with no digest.
///
/// # Returns
/// `Option<Digest>`: the combined digest, or `None` if no child has one.
pub(crate) fn combine<'a>(
    algorithm: Algorithm,
    children: impl IntoIterator<Item = Option<&'a Digest>>,
) -> Option<Digest> {
    let mut present: Vec<&Digest> = children.into_iter().flatten().collect();
    present.sort_unstable();
    match present.as_slice() {
        [] => None,
        [only] => Some((*only).clone()),
        many => {
            let mut hasher = algorithm.hasher();
            for digest in many {
                hasher.update(digest.as_str().as_bytes());
            }
            Some(Digest::from_bytes(&hasher.finalize()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACON: &str = "136F536EF23C6E50B180731D66A77B4A09947D20BCFA0C536F10951F8FAD1F28";
    const ZOMBIE: &str = "83D5B610FA33E2860533838D09A40FDA87606DCB77F22EE41198BC0DBB9590F9";
    const FOLDER_B: &str = "45967652B9AA242A1EC07B816B6A8C8BD3ECEA35A9EA1FC7ADCCD569F23B3AFF";

    /// Builds a digest from its hex text.
    ///
    /// # Arguments
    /// * `text` (`&str`): uppercase hex.
    ///
    /// # Returns
    /// `Digest`: wrapping `text`.
    fn d(text: &str) -> Digest {
        Digest(text.to_string())
    }

    /// Bytes encode as uppercase hex, two characters each.
    #[test]
    fn hex_encoding_is_uppercase_and_zero_padded() {
        assert_eq!(Digest::from_bytes(&[]).as_str(), "");
        assert_eq!(
            Digest::from_bytes(&[0x00, 0x0A, 0xFF, 0x10]).as_str(),
            "000AFF10"
        );
    }

    /// No children, or only children without digests, give no digest.
    #[test]
    fn no_digests_gives_none() {
        assert_eq!(combine(Algorithm::Sha256, []), None);
        assert_eq!(combine(Algorithm::Sha256, [None, None]), None);
    }

    /// One digest passes through without being hashed again.
    #[test]
    fn one_digest_passes_through() {
        let only = d(BACON);
        assert_eq!(
            combine(Algorithm::Sha256, [None, Some(&only), None]),
            Some(only)
        );
    }

    /// Two digests match the digest v1 produced for `folder-b`, in either order.
    #[test]
    fn two_digests_match_the_v1_value_in_either_order() {
        let (bacon, zombie) = (d(BACON), d(ZOMBIE));
        let expected = Some(d(FOLDER_B));
        assert_eq!(
            combine(Algorithm::Sha256, [Some(&bacon), Some(&zombie)]),
            expected
        );
        assert_eq!(
            combine(Algorithm::Sha256, [Some(&zombie), Some(&bacon)]),
            expected
        );
    }

    /// Children without a digest do not change the result.
    #[test]
    fn missing_digests_are_ignored() {
        let (bacon, zombie) = (d(BACON), d(ZOMBIE));
        assert_eq!(
            combine(Algorithm::Sha256, [None, Some(&zombie), None, Some(&bacon)]),
            Some(d(FOLDER_B))
        );
    }

    /// Repeated children count each time.
    #[test]
    fn repeats_count() {
        let bacon = d(BACON);
        let twice = combine(Algorithm::Sha256, [Some(&bacon), Some(&bacon)]);
        assert_ne!(twice, Some(bacon));
        assert!(twice.is_some());
    }

    /// Sorting is by bytes of the uppercase text, so digits come before letters.
    #[test]
    fn sorting_is_bytewise() {
        let (low, high) = (d("1F"), d("A0"));
        let mut hasher = Algorithm::Md5.hasher();
        hasher.update(b"1FA0");
        let expected = Digest::from_bytes(&hasher.finalize());
        assert_eq!(
            combine(Algorithm::Md5, [Some(&high), Some(&low)]),
            Some(expected)
        );
    }
}
