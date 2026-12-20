# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Repository scaffold: a Cargo workspace with empty `fsdigest-core` and
  `fsdigest-cli` crates, a single-source `VERSION` file with a
  `sync-version` tool that stamps it into the manifests, and the license,
  security and contribution files. There is no hashing functionality yet.
