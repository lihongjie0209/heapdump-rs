# Dependency license provenance

The listed objc2 workspace crates publish SPDX license declarations, but their
crates.io archives do not include the workspace LICENSE.md to which they link.
The adjacent files preserve that declaration from each crate's exact upstream
revision recorded in .cargo_vcs_info.json. sources.json records URLs and SHA-256.
No upstream implementation is copied here.

The selected license is MIT (one of dispatch2's declared alternatives). MIT.txt
is the unmodified standard template from GitHub's MIT license endpoint; template
placeholders are not asserted to be upstream copyright notices. Original upstream
licensing statements are included alongside it, rather than inventing notices.
The packaging script checks revision and file digests, and keeps raw texts in
release archives in addition to its dependency license index. Unknown missing
licenses remain a packaging error.
