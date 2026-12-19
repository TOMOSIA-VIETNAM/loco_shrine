# Security Policy

## Supported versions

Security fixes are released for the latest `major.minor` line of `loco_shrine`.

## Reporting a vulnerability

Do **not** open a public issue. Report privately through GitHub
[private vulnerability reporting](https://github.com/TOMOSIA-VIETNAM/loco_shrine/security/advisories/new).

Please include: affected version, a minimal setup and upload that reproduces the
problem, and the impact you expect (arbitrary file read/write, access to private
files, content spoofing, denial of service, ...). We aim to acknowledge a report
within 5 working days and to agree a disclosure date with you before publishing a fix.

## Security model

Uploads and their metadata come from clients, so `loco_shrine` treats them as hostile:

* **Client metadata is not trusted.** For files uploaded directly (browser to S3,
  or a cached JSON sent back with a form), `Attacher::refresh_metadata` re-extracts
  `size`, `mime_type`, dimensions... from the stored content. Call it (then
  validate) before promoting such files. `DetermineMimeType` looks at magic bytes
  first; text content is only refined by extension to text/JSON/XML types.
* **No path escape.** The `FileSystem` storage rejects ids that leave its
  directory (`..`, absolute paths). Generated locations are random; user input
  is limited to the extension, and per-user locations sanitise the user id to a
  single safe segment.
* **Endpoints do no authentication**, like Shrine's. Protect `upload_endpoint`,
  `presign_endpoint` and `download_endpoint` with a middleware or an
  `Authorizer`; decide who the user is from your authenticated session, never
  from a request parameter. An unprotected upload endpoint lets anyone fill your
  storage.
* **Downloads.** The download endpoint serves only the storages you list, sets
  `X-Content-Type-Options: nosniff` and derives the content type from the file
  name. For private files use `UrlSigner` (HMAC-SHA256 over `<storage>/<id>` and
  `expires_at`, verified in constant time): use a long random secret (32+ bytes),
  keep it out of the repository and rotate it if it leaks, which invalidates
  every issued link. With S3, `Storage::url` returns presigned URLs.
* **Bounded work, but buffered.** Files are held in memory: set `max_size` on the
  endpoint, `Validation::max_size`, and a body limit on the route. Presigned
  uploads bypass the app, so limit sizes in the storage policy as well.
* **Validate what you promote.** Cached files are not auto-expired and their
  content is untrusted until validated: use `Validation` (MIME types,
  extensions, size, dimensions), `remove_invalid`, and clean the cache storage
  periodically.
* **`remote_url`** (feature) fetches a URL chosen by the client: restrict hosts
  and sizes to avoid SSRF and resource exhaustion.
