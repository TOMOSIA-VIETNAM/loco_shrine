# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project follows
[Semantic Versioning](https://semver.org/) (while below 1.0, minor versions may
contain breaking changes).

## [Unreleased]

### Added
- README (en/vi/ja): installation guide for Loco apps.
- This changelog.

### Changed
- Dependencies: `sha2` 0.11, `hmac` 0.13, `reqwest` 0.13.

## [0.1.1] - 2026-12-19

### Added
- `CONTRIBUTING.md` and `SECURITY.md`.
- README (en/vi/ja): CI, crates.io, docs.rs, downloads and license badges.

### Changed
- CI and release workflows use only GitHub-owned actions, because of the
  organization's policy.
- Dependency updates: `infer` 0.22, `imagesize` 0.15, `md-5` 0.11, `base64` 0.23,
  `object_store` 0.14, `actions/checkout` 7, `actions/cache` 6.

## [0.1.0] - 2026-12-19

First release: Shrine-style file attachments for Loco.

### Added
- `Shrine` uploader, `UploadedFile` (Shrine-compatible JSON) and `Attacher`
  (assign, cache, validate, promote).
- Storages: `FileSystem`, `Memory` and `ObjectStoreStorage` (S3 presigned URLs
  with the `s3` feature).
- Plugins for MIME type detection, image dimensions, signatures, custom metadata,
  file locations, validations, derivatives, data URIs, remote URLs and
  background deletion.
- Upload, presign and download endpoints, `ShrineRoutes`, the `Authorizer` hook
  and HMAC signed URLs (`UrlSigner`).
- Loco integration: `ShrineInitializer` and `ShrineExt`.
- READMEs in English, Vietnamese and Japanese; CI and release workflows.

[Unreleased]: https://github.com/TOMOSIA-VIETNAM/loco_shrine/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/TOMOSIA-VIETNAM/loco_shrine/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/TOMOSIA-VIETNAM/loco_shrine/releases/tag/v0.1.0
