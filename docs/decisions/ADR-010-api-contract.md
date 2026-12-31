# ADR-010: The API contract

- Status: generation from the route types accepted by GPT for the development draft. A hand-written first version was accepted by GPT only as interim development evidence.
- Date: 2026-12-30

## Context

ARCHITECTURE section 8 asks for OpenAPI generated from the route types, with drift checked.

## Decision

Derive `crates/mediarr-app/openapi.json` with `utoipa` 6.0.0 (MIT or Apache-2.0), as a **development dependency**: the derives and route annotations are compiled only for tests, so the server binary neither contains nor serves any of it. Response types use enums for their closed sets of values, so the document takes them from the code.

`http/contract_tests.rs` fails if the committed file differs from the generated one, if a `/api/v1/` path in the non-test source is missing from it, if a path accepts different methods or session rules, or if a reply from the running router has a different status, error code or shape. The tests only read it. An intended change is written by a separate ignored test, run by name and only in a disposable copy of the source: `cargo test -p mediarr-app regenerate_openapi_document -- --ignored`. It refuses a link or anything that is not a file, and renames a new file into place.

## Limits and open requirements

Generated is not the same as verified:

- **Validation is manual.** The file passed the validator below; nothing runs it again when the file changes, and it says nothing about whether the server behaves as described.
- **Drift coverage is partial.** A route's path, methods, parameters and statuses are written beside its handler, not taken from the router. Request bodies and headers are not compared with behaviour. Not every documented status and code is compared with a live reply (for example `sign_in_stopped`, which takes 100 failures). The source scan is textual.
- Which error codes go with which status is text in each response description.

No client may be generated from this file, and no release may rely on it, until coverage is dealt with and validation repeats with every change.

## Validation on 30 December 2026

`openapi-spec-validator` 0.9.0 (Apache-2.0; supports OpenAPI 3.1), installed with wheels only into a disposable virtual environment on Python 3.13.2. It is not a project dependency and the document was not uploaded.

```
python -m venv venv
venv/Scripts/python -I -m pip install --only-binary :all: openapi-spec-validator==0.9.0
venv/Scripts/openapi-spec-validator --schema 3.1.0 openapi.json
```

Result: `OK`, exit 0, for the file with SHA-256 beginning `ba08abd1`. Five deliberately broken copies were each refused: no `info.version`, a dangling `$ref`, an undeclared path parameter, an unknown schema type and a response without a description.

Installed with it: jsonschema 4.26.0, jsonschema-specifications 2025.9.1, openapi-schema-validator 0.9.0, jsonschema-path 0.5.0, referencing 0.37.0, pathable 0.6.0, rpds-py 2026.12.2, attrs 26.1.0, lazy-object-proxy 1.13.1, PyYAML 6.0.5, pydantic 2.14.4, pydantic-core 2.50.5, pydantic-settings 2.16.4, annotated-types 0.9.0, typing-inspection 0.4.5, typing-extensions 4.16.0, python-dotenv 1.2.5, rfc3339-validator 0.1.4 and six 1.17.0. Package metadata reports MIT, BSD, Apache or PSF licences. These were not hash-pinned or audited for vulnerabilities.

## Alternatives

`utoipa-axum` would register routes and annotations together and close part of the gap, but puts the crate into the server. Revisit when the routes grow.
