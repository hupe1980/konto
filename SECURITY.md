# Security

## Reporting a vulnerability

Report it privately through **GitHub private vulnerability reporting**:
[Report a vulnerability](https://github.com/hupe1980/konto/security/advisories/new)
on the repository's Security tab. Please do not open a public issue, pull request
or discussion for a suspected vulnerability.

Include the affected crate or service and its version, a minimal reproducer and the
impact you expect. Use test data only: never a real name, address, IBAN, creditor
id or bill.

## What happens next

| Step | Within |
|---|---|
| Acknowledgement of the report | 5 working days |
| First assessment (accepted or not, severity, affected versions) | 14 days |
| Fix released and advisory published, coordinated with the reporter | 90 days |

## Operating konto

Who may do what is one Cedar policy, `services/kontod/policy/konto.cedar`; the
[security guide](https://hupe1980.github.io/konto/docs/security/) says how konto protects
tenants, money and events, and the limits it states openly. The NIS2 duties of risk
management, reporting and registration fall on the operating entity and its management,
not on konto [BSIG § 30 Abs. 1, § 32 Abs. 1, § 33 Abs. 1]; konto supports the entity's
supply-chain measures [BSIG § 30 Abs. 2 Satz 2 Nr. 4].

## Supported versions

Fixes go into the latest 0.x release. While konto is 0.x, a minor version may break
the API; [CHANGELOG.md](CHANGELOG.md) says what changed.
