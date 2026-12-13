# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Workspace skeleton: `octant-core`, `octant-data`, `octant-vsop87`, `octant`
  and `octant-tests`.
- `xtask` converter from the official fixed-width VSOP87 files to the
  self-describing `.octant` container, with strict validation, reproducible
  `check`, and `package` commands.
- Data packaging script producing `octant-data-v1.tar.zst` with manifest,
  checksums, NOTICE and provenance.
- CI: formatting, clippy, tests, docs, data reproducibility, feature matrix,
  `no_std` build and crate-content checks.
- Root documentation, license files and data attribution (`NOTICE`).
