# Security policy

Scorelint parses untrusted score files (MNX, MusicXML, compressed MusicXML,
MuseScore, and Dorico) and can run external rule plugins named in a
configuration file. Parser crashes, excessive memory or time on crafted input,
and ways to make Scorelint run a program the user did not configure are all in
scope.

## Reporting a vulnerability

Please report vulnerabilities privately through
[GitHub private vulnerability reporting](https://github.com/Viritura/scorelint/security/advisories/new).
Do not open a public issue. Include the Scorelint version, the command or API
call, and a minimal input file if possible.

You should receive a response within a week. Fixes are released in the next
version, and the advisory is published once a fix is available.

## Supported versions

Only the latest release receives security fixes.
