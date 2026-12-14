# Security Policy

MacuumCleaner is a macOS utility that scans for and removes files, so security and safety are taken seriously. Thank you for helping keep the project and its users safe.

## Supported Versions

Security fixes are provided for the latest released version only. Please update to the newest release before reporting an issue.

| Version        | Supported          |
| -------------- | ------------------ |
| Latest release | :white_check_mark: |
| Older releases | :x:                |

## Reporting a Vulnerability

**Please do not report security vulnerabilities through public GitHub issues, discussions, or Reddit posts.**

Use GitHub's private vulnerability reporting: go to the repository's **Security** tab and click **Report a vulnerability**. This sends the report privately to the maintainer only.

Please include as much of the following as you can:

- A description of the issue and its potential impact
- Steps to reproduce, or a proof of concept
- The affected version and your macOS version
- Any suggested fix or mitigation

## What to Expect

- **Acknowledgement** within 7 days of your report.
- **Initial assessment** (confirmed, needs more information, or not a vulnerability) within 14 days.
- **Fix and disclosure:** confirmed issues are fixed as quickly as practical. I will coordinate a disclosure date with you and credit you in the release notes unless you prefer to stay anonymous.

This is a small, volunteer-maintained project, so timelines are best-effort.

## Scope

In scope examples:

- Deleting or modifying files outside the paths the app documents
- Path traversal, symlink, or privilege-escalation issues
- Unsafe handling of user-supplied paths or configuration
- Tampered build or release artifacts, or supply-chain concerns in dependencies

Out of scope examples:

- Issues requiring physical access to an already-unlocked machine
- Vulnerabilities in third-party software with no impact on this project
- Social engineering or denial-of-service with no security impact

## Safe Harbor

If you make a good-faith effort to follow this policy, avoid harming users or their data, and give me reasonable time to respond before any public disclosure, I will not pursue action against you for your research.

## Verifying Releases

Release binaries are published on the [Releases](../../releases) page. Download only from there, and compare the published SHA-256 checksum with your download:

```
shasum -a 256 MacuumCleaner.zip
```
