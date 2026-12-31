# ADR-006: Password blocklist

- Status: optional operator file accepted by GPT for Windows development testing; coverage and the policy for enabling sign-in are undecided
- Date: 2026-12-30

## Decision

`admin create` also refuses any password listed in an optional file the operator provides. The built-in expected-values check of [ADR-005](ADR-005-first-admin.md) always applies. Nothing is bundled, downloaded or added as a dependency, and no password list was fetched.

| Item | Rule |
|---|---|
| Path | `password-blocklist.txt` in the configuration directory; no setting changes it |
| Format | UTF-8 without a byte-order mark, one whole password per line, LF or CRLF. There are no comments: a line starting with `#` is an entry |
| Matching | Both sides normalised to NFC, then exact and case-sensitive. No trimming, substrings or substitutions |
| Limits | 16 MiB per file, 1,024 bytes per line without its ending, 500,000 lines |
| Absent | Accepted, and the command says only the built-in rules were used |
| Refused | A link, anything but a regular file, on Unix any access by others, unreadable, empty, over a limit, or with an empty line, invalid UTF-8 or a control character anywhere, even after a match |

The file is read in one streaming pass after the first password entry, under the instance lock, before anything is written. It is never changed. Messages give a line number at most, never an entry, the password or a hash.

**What this does not do.** Coverage is whatever the operator put in the file. A file cut off at a line boundary cannot be detected. Extra hard links are only seen on Unix, and Windows access lists are not checked. It is not a claim to meet the NIST requirement.

**Contents.** Use only lists of common or expected passwords that you are authorised to hold and use. Never put real credentials, yours or anyone's, in the file.

**Before sign-in is enabled,** a follow-up review must decide what coverage is required, whether the file is mandatory, and how the check behaves across restarts and later password changes.

## Requirement

[NIST SP 800-63B-4](https://pages.nist.gov/800-63-4/sp800-63b/authenticators/) requires comparing the whole of a new password with known common, expected or compromised values; the list "SHOULD be of sufficient size". Sign-in stays disabled until this is settled ([ADR-005](ADR-005-first-admin.md)).

## Finding

**No source found is clearly licensed for redistributing its data, documented in provenance, and shown to cover passwords of 15 characters or more.** The search was limited: licence and documentation pages only.

| Source | What covers the data | Provenance | Size stated | Problem |
|---|---|---|---|---|
| [Pwned Passwords](https://haveibeenpwned.com/TermsOfUse) | "may be used for any lawful purpose, including within commercial products and for the benefit of third parties"; no attribution required | Breach corpus | Not on the pages read | Clause 2.1(d)(iii) also forbids distributing HIBP data and is not expressly excluded for this set. Hashes only, so entries cannot be chosen by length |
| [SecLists](https://github.com/danielmiessler/SecLists/tree/master/Passwords/Common-Credentials) | MIT for the repository | Per file, partly stated; one large list comes from leaked user name and password pairs | 5,189,454 in that list | A repository licence does not show rights over upstream data |
| [Django's list](https://docs.djangoproject.com/en/stable/topics/auth/passwords/) | Not stated | Credited to one author | 20,000 | No data licence found |
| [zxcvbn](https://github.com/dropbox/zxcvbn) | MIT, stated for the software | Partly a leaked password corpus | 30,000 | No separate data licence; built for strength estimation |
| [Probable-Wordlists](https://github.com/berzerk0/Probable-Wordlists) | CC BY-SA 4.0 | Leaked password files | About 2 billion | Share-alike terms need review; compiled from others' leaks |
| [nbp](https://github.com/cry/nbp) | MIT for the repository | Not stated | Not stated | Archived in 2020 |
| UK NCSC top 100,000 | Unknown: the article is removed and the terms page did not load | Unknown | Unknown | Cannot be assessed |

No CC0 or public-domain list was found. No source reports how many entries have 15 or more characters. Because the minimum length already removes most common passwords, a list's total size says little about what it adds here; that has to be measured.

## Options considered

| Option | For | Against |
|---|---|---|
| A. Bundle a third-party list | Works with no setup | No candidate currently qualifies |
| B. Project-written rules and list | No licence or privacy question; small | No breach evidence; cannot claim to meet the requirement |
| C. Operator supplies the Pwned Passwords file | Broad compromised coverage; nothing redistributed; offline once fetched | A very large manual download; off by default |
| D. Ask HIBP for written permission, then bundle a small most-seen subset | Works with no setup, clear rights | Needs the owner to contact a third party; most-seen entries may mostly be short |

## Not chosen now

A file in the hash format of the [official Pwned Passwords downloader](https://github.com/HaveIBeenPwned/PwnedPasswordsDownloader) would give far wider compromised coverage (option C), and asking HIBP for written permission to bundle a subset is option D. C needs a SHA-1 dependency. Either can be reconsidered at the follow-up review.

## Still to measure

How many entries of 15 or more characters a candidate list would add beyond the current rules, and how long checking a full-size file takes. Measuring a candidate means downloading it, which was not done.
