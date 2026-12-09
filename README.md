# Console

Console is a cross-platform agent workspace with a Go server, a Rust desktop app, and a native Android app.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/Adelodunpeter25/console/main/install.sh | sh
```

## Development

The repository is organized as a monorepo:

- `apps/server-go` — Go agent server and CLI
- `apps/desktop` — Rust desktop app built with GPUI
- `apps/android` — native Android app
- `proto` — shared Protocol Buffers definitions and cross-language fixtures
- `docs` — project documentation and plans

Start the development server:

```sh
make dev-server
```

Start the desktop app:

```sh
make dev-desktop
```

Build and run the Android app:

```sh
make dev-mobile
```

Run project checks:

```sh
make check
make desktop-check
```

Build the server:

```sh
make build-server
```

Run `make help` for the full command list.
