// SPDX-License-Identifier: MIT OR Apache-2.0

//! The hash algorithms fsdigest supports.

use std::fmt;

use digest::DynDigest;

use crate::error::Error;

/// A hash algorithm. The default, `Sha256`, matches grumptech-fs-hasher.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Algorithm {
    /// MD5, 128 bits. Kept for compatibility; not collision resistant.
    Md5,
    /// SHA-1, 160 bits. Kept for compatibility; not collision resistant.
    Sha1,
    /// SHA-224.
    Sha224,
    /// SHA-256.
    #[default]
    Sha256,
    /// SHA-384.
    Sha384,
    /// SHA-512.
    Sha512,
}

impl Algorithm {
    /// Every supported algorithm, in ascending digest size.
    pub const ALL: [Algorithm; 6] = [
        Algorithm::Md5,
        Algorithm::Sha1,
        Algorithm::Sha224,
        Algorithm::Sha256,
        Algorithm::Sha384,
        Algorithm::Sha512,
    ];

    /// Returns the lowercase name used on the command line and in output.
    ///
    /// # Returns
    /// `&'static str`: one of `md5`, `sha1`, `sha224`, `sha256`, `sha384`, `sha512`.
    pub fn name(self) -> &'static str {
        match self {
            Algorithm::Md5 => "md5",
            Algorithm::Sha1 => "sha1",
            Algorithm::Sha224 => "sha224",
            Algorithm::Sha256 => "sha256",
            Algorithm::Sha384 => "sha384",
            Algorithm::Sha512 => "sha512",
        }
    }

    /// Looks an algorithm up by name, ignoring ASCII case.
    ///
    /// # Arguments
    /// * `text` (`&str`): a name such as `sha256` or `SHA256`.
    ///
    /// # Returns
    /// `Result<Algorithm, Error>`: the matching algorithm.
    ///
    /// # Errors
    /// `Error::UnknownAlgorithm` if `text` is not one of the six names.
    pub fn parse(text: &str) -> Result<Algorithm, Error> {
        Algorithm::ALL
            .into_iter()
            .find(|algorithm| algorithm.name().eq_ignore_ascii_case(text))
            .ok_or_else(|| Error::UnknownAlgorithm(text.to_string()))
    }

    /// Creates a fresh hasher for this algorithm.
    ///
    /// The result is a trait object (`Box<dyn DynDigest>`), which lets one
    /// code path hash with any algorithm chosen at run time, much as a Swift
    /// `any HashFunction` would. Each algorithm is a different concrete type,
    /// so the `Box` puts it on the heap behind one common interface.
    ///
    /// # Returns
    /// `Box<dyn DynDigest>`: an empty hasher ready for `update`.
    pub(crate) fn hasher(self) -> Box<dyn DynDigest> {
        match self {
            Algorithm::Md5 => Box::new(md5::Md5::default()),
            Algorithm::Sha1 => Box::new(sha1::Sha1::default()),
            Algorithm::Sha224 => Box::new(sha2::Sha224::default()),
            Algorithm::Sha256 => Box::new(sha2::Sha256::default()),
            Algorithm::Sha384 => Box::new(sha2::Sha384::default()),
            Algorithm::Sha512 => Box::new(sha2::Sha512::default()),
        }
    }
}

impl fmt::Display for Algorithm {
    /// Writes the lowercase algorithm name.
    ///
    /// # Arguments
    /// * `f` (`&mut fmt::Formatter`): the destination.
    ///
    /// # Returns
    /// `fmt::Result`: `Ok` unless the destination fails.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::digest::Digest;

    /// Hashes `abc` with one algorithm and returns the digest text.
    ///
    /// # Arguments
    /// * `algorithm` (`Algorithm`): the algorithm to use.
    ///
    /// # Returns
    /// `String`: the uppercase hex digest.
    fn abc(algorithm: Algorithm) -> String {
        let mut hasher = algorithm.hasher();
        hasher.update(b"abc");
        Digest::from_bytes(&hasher.finalize()).to_string()
    }

    /// Every algorithm reproduces its published test vector for `abc`.
    #[test]
    fn known_answers_for_abc() {
        assert_eq!(abc(Algorithm::Md5), "900150983CD24FB0D6963F7D28E17F72");
        assert_eq!(
            abc(Algorithm::Sha1),
            "A9993E364706816ABA3E25717850C26C9CD0D89D"
        );
        assert_eq!(
            abc(Algorithm::Sha224),
            "23097D223405D8228642A477BDA255B32AADBCE4BDA0B3F7E36C9DA7"
        );
        assert_eq!(
            abc(Algorithm::Sha256),
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
        );
        assert_eq!(
            abc(Algorithm::Sha384),
            "CB00753F45A35E8BB5A03D699AC65007272C32AB0EDED1631A8B605A43FF5BED8086072BA1E7CC2358BAECA134C825A7"
        );
        assert_eq!(
            abc(Algorithm::Sha512),
            "DDAF35A193617ABACC417349AE20413112E6FA4E89A97EA20A9EEEE64B55D39A2192992A274FC1A836BA3C23A3FEEBBD454D4423643CE80E2A9AC94FA54CA49F"
        );
    }

    /// Names parse in any ASCII case and round-trip through `name`.
    #[test]
    fn parse_is_case_insensitive_and_round_trips() {
        for algorithm in Algorithm::ALL {
            assert_eq!(Algorithm::parse(algorithm.name()).unwrap(), algorithm);
            assert_eq!(
                Algorithm::parse(&algorithm.name().to_uppercase()).unwrap(),
                algorithm
            );
        }
    }

    /// Unknown names, the empty string and near misses are rejected.
    #[test]
    fn parse_rejects_unknown_names() {
        for bad in ["", "bogus", "sha-256", "sha3", "sha256 "] {
            assert!(matches!(
                Algorithm::parse(bad),
                Err(Error::UnknownAlgorithm(_))
            ));
        }
    }

    /// The default matches v1's default, SHA-256.
    #[test]
    fn default_is_sha256() {
        assert_eq!(Algorithm::default(), Algorithm::Sha256);
    }
}
