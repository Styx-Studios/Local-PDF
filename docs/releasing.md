# Releasing Local PDF

This file covers only the details of this app.

1. Bump: `cargo xtask version set X.Y.Z` (the single source is `[workspace.package] version`).
2. Commit, tag `vX.Y.Z`, push. `.github/workflows/release.yml` builds and publishes:
   Windows (`.msi` per machine and per user, portable `.zip`) and Linux (`.AppImage`, `.deb`, `.rpm`,
   `.tar.gz` FHS with `install.sh`), with `SHA256SUMS.txt`.
3. Signature: the secrets live in the repository's `release` environment; without them the build
   comes out unsigned, with a warning (that is what lets a fork build).

Local packaging: `packaging/windows/package.ps1` and `packaging/linux/package.sh`. No other
platform is published by this fork.
