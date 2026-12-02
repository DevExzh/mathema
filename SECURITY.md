# Security policy

mathema parses untrusted input: LaTeX, MathML, OMML, UnicodeMath and binary
MTEF from documents and web forms. Its readers and writers are meant to fail
with a typed error, never to crash, hang or exhaust memory, within the limits
of `Config` (`max_input_bytes`, `max_nodes`, `max_depth`), `RequestControl`,
`OutputLimits`, `SvgLimits` and `RasterLimits`.

## Reporting a vulnerability

Please report vulnerabilities privately through GitHub's private vulnerability
reporting: open the repository's **Security** tab and choose **Report a
vulnerability** (<https://github.com/DevExzh/mathema/security/advisories/new>).
Do not open a public issue, pull request or discussion for a suspected
vulnerability.

A useful report includes:

- the mathema version or commit, the enabled features and the target
  (native, `wasm32`);
- the input that triggers the problem (attach it as a file when it is binary or
  large) and the API call or CLI command used;
- what happens (panic, abort, hang, memory or output size, output that executes
  or loads content) and what you expected.

The report stays private to the maintainers until an advisory is published.
We will acknowledge it, agree on a disclosure date with you (normally once a
fixed release is available) and credit you in the advisory unless you prefer
otherwise.

## What counts

In scope, with default or documented limits in place:

- a panic, abort, stack overflow or infinite loop on any input;
- memory, time or output size far beyond what the configured limits allow;
- XML external entity resolution or entity expansion in the MathML and OMML
  readers;
- output that carries live content from the input: script or external
  references in SVG, or LaTeX commands that `UndefinedCommands::Escape` or the
  dangerous-command lists should have neutralised;
- unsound `unsafe` code.

Out of scope: resource use with limits explicitly disabled (`None`,
`OutputLimits::unlimited()`), differences in rendering fidelity, and
vulnerabilities in dependencies that do not affect mathema (report those
upstream; `cargo audit` runs in CI).

## Supported versions

Security fixes are made on the latest release and on `main`.
