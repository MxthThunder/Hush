# Code signing policy

**Status:** Hush is applying to the [SignPath Foundation](https://signpath.org)
open-source program. Until that is approved, `hush.exe` and `hush-arm64.exe` on
the Releases page are not signed, so Windows SmartScreen may warn the first
time you run them. The Microsoft Store version is signed by Microsoft.

Once approved, release builds will say:
Free code signing provided by [SignPath.io](https://signpath.io), certificate by
[SignPath Foundation](https://signpath.org).

## What gets signed

Only these files, built by GitHub Actions
([`build.yml`](.github/workflows/build.yml)) from this public repository
(`MxthThunder/Hush`) for a published release:

- `hush.exe` (x64)
- `hush-arm64.exe` (ARM64)

Nothing built on a personal computer is signed, and no third-party programs
are signed with this project's certificate.

## Team

| Role | Who | What they may do |
| --- | --- | --- |
| Author and committer | [Freddy Matthew R (@MxthThunder)](https://github.com/MxthThunder) | Changes code and merges pull requests |
| Reviewer | [Freddy Matthew R (@MxthThunder)](https://github.com/MxthThunder) | Reviews every pull request from others before it's merged |
| Approver | [Freddy Matthew R (@MxthThunder)](https://github.com/MxthThunder) | Approves each signing request for a release |

Everyone with access uses multi-factor authentication on GitHub and SignPath.

## Privacy

Hush sends no information to any system unless you ask it to. The two
exceptions, both described in [PRIVACY.md](PRIVACY.md), are the daily update
check (`hush.exe` only, can be turned off) and downloading sender photos (off
unless you turn it on).

## Checking a signature

```powershell
Get-AuthenticodeSignature .\hush.exe | Format-List Status, SignerCertificate
```
