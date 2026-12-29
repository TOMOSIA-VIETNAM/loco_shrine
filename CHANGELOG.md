# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project follows
[Semantic Versioning](https://semver.org/) (while below 1.0, minor versions may
contain breaking changes).

## [Unreleased]

## [0.2.0] - 2026-12-29

Attachment behaviour now follows Shrine 3 more closely. Contains breaking changes.

### Added
- `ShrineBuilder::restore_cached_data`: re-extract the metadata of an assigned
  cached file before validating it.
- README (en/vi/ja): installation guide for Loco apps and a warning about
  presigned uploads.
- This changelog.

### Changed
- **Breaking:** `Attacher::add_derivatives` and `create_derivatives` no longer
  delete a replaced derivative. Delete it yourself after the record was saved.
- **Breaking:** `DetermineMimeType` types unknown binary content as
  `application/octet-stream` instead of using the filename extension, and always
  replaces the client's content type (`null` for empty data).
- Dependencies: `sha2` 0.11, `hmac` 0.13, `reqwest` 0.13.

### Removed
- **Breaking:** `ShrineBuilder::delete_promoted`. Cached files are kept after
  promotion, so expire the cache storage with a scheduled task or a bucket
  lifecycle rule.

### Fixed
- **Security:** `remove_invalid` no longer deletes an assigned cached file, which
  could belong to another user. It deletes only files the attacher uploaded
  itself (including invalid ones uploaded with `attach`).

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

[Unreleased]: https://github.com/TOMOSIA-VIETNAM/loco_shrine/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/TOMOSIA-VIETNAM/loco_shrine/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/TOMOSIA-VIETNAM/loco_shrine/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/TOMOSIA-VIETNAM/loco_shrine/releases/tag/v0.1.0
