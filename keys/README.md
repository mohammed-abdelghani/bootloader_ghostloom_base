# keys/ — test-only signing material (P5-06)

`test-signing.key` / `test-signing.pub` are **throwaway test keys** used to
prove the SBOM/signing pipeline in CI. They protect nothing — never use
them for a release. Production keys live outside the repo (HSM/KMS) and are
introduced by the release process (P5-11 gate).
