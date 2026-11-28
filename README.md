# envguard

A fast, dependency-light CLI linter and validator for `.env` files. `envguard`
compares your `.env` against `.env.example` (or validates a single `.env` file)
and catches common configuration bugs before deployment.

## Installation

```sh
cargo install --path .
```

This installs the `envguard` binary into your Cargo bin directory
(`~/.cargo/bin` on Unix, `%USERPROFILE%\.cargo\bin` on Windows).

## Usage

```sh
envguard check [OPTIONS]
```

### Options

| Flag              | Default        | Description                                                        |
| ----------------- | -------------- | ------------------------------------------------------------------ |
| `--env <PATH>`    | `.env`         | The environment file to validate.                                  |
| `--example <PATH>`| `.env.example` | Template to compare against. Used only if the file exists.         |
| `--strict`        | off            | Treat warnings as failures (exit code `1`).                        |
| `--json`          | off            | Emit machine-readable JSON diagnostics.                            |

### Examples

Compare `.env` against `.env.example` (the default):

```sh
envguard check
```

Validate a single file without a template:

```sh
envguard check --env config/production.env
```

Fail on warnings too, and print JSON for CI:

```sh
envguard check --strict --json
```

### Exit codes

| Code | Meaning                                                            |
| ---- | ----------------------------------------------------------------- |
| `0`  | No errors (and no warnings under `--strict`).                     |
| `1`  | Errors found, or warnings found under `--strict`.                 |
| `2`  | The check could not run (e.g. a file could not be read).          |

## What it checks

- **Missing keys** — keys in `.env.example` that are absent from `.env`.
- **Extra keys** — keys in `.env` that are not documented in `.env.example`
  (reported as a warning).
- **Duplicate keys** — the same key defined more than once in one file.
- **Empty or placeholder values** — values that are empty, or still set to
  `changeme`, `TODO`, `your_api_key`, or a `<...>` placeholder.
- **Invalid syntax** — lines missing `=`, invalid key characters (keys must
  match `[A-Z0-9_]`), and unquoted values containing spaces or an unescaped `#`.

Quoted values may contain `=`, `#` and spaces freely:

```dotenv
# .env
DATABASE_URL="postgres://user:pass@host:5432/db?sslmode=require"
GREETING="hello world"
API_KEY=sk-abc123
```

## License

MIT OR Apache-2.0