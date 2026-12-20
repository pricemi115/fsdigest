// SPDX-License-Identifier: MIT OR Apache-2.0

//! Build script: passes the build number to the compiler.
//!
//! The release build sets `FSDIGEST_BUILD_NUMBER` (`Major.Minor.YYYYMMDDxx`).
//! Without it the tool reports the build as `dev`.

/// Reads `FSDIGEST_BUILD_NUMBER` and exposes it as `FSDIGEST_BUILD`.
///
/// # Arguments
/// None.
///
/// # Returns
/// `()`: instructions for Cargo are printed on standard output.
///
/// # Errors
/// Panics, which fails the build, if the value holds anything but letters,
/// digits, `.`, `-` or `_`, since it ends up inside a Cargo directive.
fn main() {
    println!("cargo:rerun-if-env-changed=FSDIGEST_BUILD_NUMBER");
    let build = std::env::var("FSDIGEST_BUILD_NUMBER").unwrap_or_else(|_| "dev".to_string());
    assert!(
        !build.is_empty()
            && build
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')),
        "FSDIGEST_BUILD_NUMBER may hold only letters, digits, '.', '-' and '_': {build:?}"
    );
    println!("cargo:rustc-env=FSDIGEST_BUILD={build}");
}
