// SPDX-License-Identifier: MIT OR Apache-2.0

//! Build script: sets up the linker flags a Node add-on needs.

/// Runs napi-build's platform setup.
///
/// # Arguments
/// None.
///
/// # Returns
/// `()`: instructions for Cargo are printed on standard output.
fn main() {
    napi_build::setup();
}
