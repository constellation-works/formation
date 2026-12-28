---
type: context
summary: "Security policy: private reporting, supported releases, scope, trust model and known limits"
last_validated: 2026-12-27
created_date: 2026-12-27
updated_date: 2026-12-28
---

# Security policy

## Reporting a vulnerability

[Report vulnerabilities privately on GitHub](https://github.com/constellation-works/formation/security/advisories/new). Don't use public issues, pull requests or discussions for security reports.

Include the affected version or commit, your environment, steps to reproduce, and what happened versus what you expected. A proof of concept or proposed fix is optional.

We aim to acknowledge reports within 7 days and triage them within 30 days on a best-effort basis. If we decline a report, we'll explain why. Once a patch is ready, we'll coordinate disclosure with you and credit you in the advisory unless you prefer otherwise.

## Supported versions

Fixes ship in the latest release. Older releases do not receive backports.

## Trust model

Formation coordinates agent sessions that all run as you, under one operating-system account.

- **The account is the boundary.** For its records, Formation refuses a home folder that other accounts can open. It does not separate one session from another, or a session from you.
- **Names are labels.** Seats, ranks and `general` say who a record is about. Formation refuses many mix-ups, such as a session joining as `general`, but a name is not proof of identity.
- **Records are an audit trail.** Requests, grants, rules and mail show what was recorded, by which seat and when. They are not a permission system for your repositories or accounts, and any process running as you can change the files that hold them.
- **A relayed answer is a report.** An answer a seat records for you says which seat relayed it. Formation cannot check it against what you said.
- **Mail is data.** A message from another seat is a request and never an approval.

Where something must be enforced, use a control outside Formation: your agent provider's permissions and sandbox, branch protection, or a separate account.

## Scope

**In scope**

- Access to Formation's records by another operating-system account.
- `formation update` or an installer accepting a release whose signature or checksum does not verify.
- `formation init`, `formation update` or an installer writing outside the folders it manages.
- Text in mail, records or catalogs that makes Formation run a command, or that hides or changes what a terminal shows.
- Formation showing a record under a different seat or time than the one it stored.

**Out of scope**

- What a process already running as you can do to your files, including Formation's.
- An agent that acts on a message or record against its instructions. Report it as an ordinary issue if Formation's wording led it there.
- Vulnerabilities in dependencies, which belong upstream, and in agent providers' own apps.
- Forks and third-party redistributions.
