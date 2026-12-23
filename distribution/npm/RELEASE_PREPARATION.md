# Release preparation

`4.0.0-preview.5` contains the work of pull request 56. The order of a release:

1. Pass native CI and security checks on the final source.
2. Tag that exact source and build all five actual-runner CLI artifacts.
3. Verify assembled source identity, binary versions, sizes, SHA-256 hashes, platform smoke
   results, Linux static linkage and complete license notices.
4. Publish the verified GitHub prerelease so HTTPS asset downloads are available.
5. Replace the package manifest and notices with those verified outputs, update the README,
   pack it and pass real global installs on all five platforms.
6. Publish npm separately, verify an exact-version registry installation, then promote
   `latest` and update public installation guidance.

The tag, assets and registry history of earlier previews stay as they are. The tag
`v4.0.0-preview.2` belongs to a failed build and has no package. Evidence of the last
release: [preview 4](../../docs/NATIVE_RELEASE_PREVIEW4.md).
