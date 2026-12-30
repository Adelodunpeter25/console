.PHONY: dev-server dev-console dev-mobile dev-desktop build-desktop package-desktop build-server install build-android check proto web-check web-build help

# Where `console upgrade` and this target install the binary (matches
# resolveUpgradeTarget's CONSOLE_INSTALL_DIR fallback in upgrade.go).
# Windows (Git Bash/MSYS make) runs uname as MINGW64_NT-*, so detect it by
# prefix rather than equality, and give the binary its .exe suffix.
IS_WINDOWS := $(filter MINGW% MSYS% CYGWIN%,$(shell uname -s))
EXEEXT := $(if $(IS_WINDOWS),.exe,)

# Where `console upgrade` and this target install the binary (matches
# resolveUpgradeTarget's CONSOLE_INSTALL_DIR fallback in upgrade.go).
# On Windows that is %LOCALAPPDATA%\\Console\\bin; Git Bash expands
# $LOCALAPPDATA to a unix-style path, so convert it here.
ifdef IS_WINDOWS
LOCALAPPDATA_UNIX ?= $(shell cygpath -u "${LOCALAPPDATA:-$HOME/AppData/Local}" 2>/dev/null || echo "$HOME/AppData/Local")
INSTALL_DIR ?= $(LOCALAPPDATA_UNIX)/Console/bin
else
INSTALL_DIR ?= $(HOME)/.local/bin
endif

# Dev binaries run from the go-build cache or the repo root, not the install
# dir, so point libvoxl's runtime loader at the copy fetch-voxl-lib.sh stages.
# Windows has no libvoxl build; the path is still named (the loader misses
# gracefully) so dev-server needs no platform branch.
VOXL_LIB ?= $(CURDIR)/apps/server-go/third_party/voxl/libvoxl.$(if $(filter Darwin,$(shell uname -s)),dylib,$(if $(IS_WINDOWS),dll,so))

# Default target
.DEFAULT_GOAL := help

## dev-server: Start the Go agent server in dev mode (uses ~/.console-dev storage)
##   Usage: make dev-server              (dev: port 3000, ~/.console-dev storage)
##          make dev-server PORT=3001    (dev: port 3001)
## Runs the server directly rather than through `console start`: this is a
## foreground server, not a managed daemon, and it must not refuse to start
## because a daemon from another mode is running.
PORT ?=
dev-server:
	@echo "To link this server to your account: CONSOLE_ENV=dev go -C apps/server-go run ./cmd/console login"
	CONSOLE_ENV=dev VOXL_LIB_PATH=$(VOXL_LIB) $(if $(PORT),PORT=$(PORT),) \
	go -C apps/server-go run ./cmd/server

## dev-console: Start the console agent as a background daemon (survives closing terminal)
##   Usage: make dev-console            (dev: port 3000, ~/.console-dev storage)
##          make dev-console PORT=3001  (prod: port 3001, ~/.console storage)
## Dev (default port) sets CONSOLE_ENV=dev so daemon paths resolve
## ~/.console-dev, matching the desktop's separate dev bundle identifier.
## Builds the Go binary first.
dev-console: build-server
	CONSOLE_ENV=$(if $(PORT),,dev) VOXL_LIB_PATH=$(VOXL_LIB) ./console$(EXEEXT) start -p $(if $(PORT),$(PORT),3000)

## dev-mobile: Build and run the native Android app in dev mode
##   Installs debug APK and launches the app on Android emulator/device
##   Requires Android SDK and emulator running or device connected via adb
dev-mobile:
	@if [ ! -f apps/android/key.properties ]; then \
		echo "error: apps/android/key.properties is missing." >&2; \
		echo "Fresh worktrees don't include gitignored signing files, and Gradle would silently fall back to a throwaway debug key." >&2; \
		echo "Link it (and apps/android/keystore) from your main checkout, then verify:" >&2; \
		echo "  cd apps/android && ./gradlew :app:signingReport -q  # debug must show 'Config: release'" >&2; \
		exit 1; \
	fi
	cd apps/android && ./gradlew installDebug && adb shell am start -n com.console.mobile.dev/com.console.mobile.MainActivity

## dev-desktop: Build and launch the GPUI desktop app in dev mode (Console Dev.app)
dev-desktop:
	bash apps/desktop/scripts/dev.sh

## package-desktop: Package the GPUI desktop app into a production macOS .app bundle (Console.app)
package-desktop:
	bash apps/desktop/scripts/package.sh

## build-desktop: Build the GPUI desktop app for production
build-desktop:
	cargo build --release --manifest-path apps/desktop/Cargo.toml

## desktop-check: Fast typecheck of the GPUI desktop app (locked deps)
desktop-check:
	cargo check --locked --manifest-path apps/desktop/Cargo.toml

## web-check: Typecheck the web client (run bun install in apps/web first)
web-check:
	cd apps/web && bun run check

## web-build: Build the web client for production
web-build:
	cd apps/web && bun run build

## build-server: Compile the multi-call `console` binary (Go CLI + agent server)
## (`console start` re-executes itself with CONSOLE_SERVE=1 to BE the daemon)
## On Windows the output is console.exe and the daemon is stopped first,
## because Windows will not replace a running executable.
build-server:
ifeq ($(IS_WINDOWS),)
	go -C apps/server-go build -ldflags="-s -w" -trimpath -o ../../console ./cmd/console
	CGO_ENABLED=0 go -C apps/server-go build -ldflags="-s -w" -trimpath -o ../../console-box-exec ./cmd/boxexec
else
	go -C apps/server-go build -ldflags="-s -w" -trimpath -o ../../console$(EXEEXT) ./cmd/console
endif

## install: Build the Go server from source and swap it into $(INSTALL_DIR)
##   (default ~/.local/bin), stopping and restarting the daemon around the
##   swap, and stage the fff + cua native sidecars next to the binary (the
##   fetch scripts download this host's builds from the pinned releases).
##   Same effect as `console upgrade` but from your local checkout instead
##   of downloading a release — for testing unreleased fixes.
install: build-server
	@mkdir -p "$(INSTALL_DIR)"
	@bash apps/server-go/scripts/fetch-fff-lib.sh && \
		bash apps/server-go/scripts/fetch-cua-lib.sh && \
		cp apps/server-go/third_party/fff/libfff_c.* "$(INSTALL_DIR)/" && \
		cp apps/server-go/third_party/cua/*driver_sdk.* "$(INSTALL_DIR)/" || \
		echo "NOTE: sidecar fetch failed; file search and computer-use may be unavailable (rerun scripts/fetch-fff-lib.sh and fetch-cua-lib.sh)." >&2
	@bash apps/server-go/scripts/fetch-voxl-lib.sh && \
		cp apps/server-go/third_party/voxl/libvoxl.* "$(INSTALL_DIR)/" || \
		echo "NOTE: voxl fetch failed; Computer streaming tab may be unavailable (rerun scripts/fetch-voxl-lib.sh)." >&2
	@bash apps/server-go/scripts/fetch-tinyasr-lib.sh && \
		cp apps/server-go/third_party/tinyasr/libtinyasr.* "$(INSTALL_DIR)/" || \
		echo "NOTE: tinyasr fetch failed; local speech-to-text may be unavailable (rerun scripts/fetch-tinyasr-lib.sh)." >&2
	@was_running=0; \
	if [ -x "$(INSTALL_DIR)/console$(EXEEXT)" ] && "$(INSTALL_DIR)/console$(EXEEXT)" status | grep -q "is running"; then \
		was_running=1; \
		echo "Stopping running daemon..."; \
		"$(INSTALL_DIR)/console$(EXEEXT)" stop; \
	fi; \
	mv ./console$(EXEEXT) "$(INSTALL_DIR)/console$(EXEEXT)"; \
	if [ -x ./console-box-exec ]; then mv ./console-box-exec "$(INSTALL_DIR)/console-box-exec"; fi; \
	touch "$(INSTALL_DIR)/.console-pinned"; \
	echo "Installed $(INSTALL_DIR)/console$(EXEEXT) (auto-update paused; 'console upgrade' resumes it)"; \
	if [ "$$was_running" = "1" ]; then \
		echo "Restarting daemon on the new binary..."; \
		"$(INSTALL_DIR)/console$(EXEEXT)" start; \
	else \
		echo "Daemon was not running. Run 'console start' to launch it."; \
	fi

## build-android: Build the native Android app for release
build-android:
	cd apps/android && ./gradlew assembleRelease

## check: Vet the Go server
check:
	go -C apps/server-go vet ./...

## proto: Regenerate Go protobuf types from proto/ (buf preferred, protoc fallback)
proto:
	@if command -v buf >/dev/null 2>&1; then \
		buf generate --template proto/buf.gen.yaml proto; \
	else \
		echo "buf not found, falling back to protoc..."; \
		GOBIN=$$(go env GOPATH)/bin; \
		mkdir -p apps/server-go/internal/gen; \
		(ls $$GOBIN/protoc-gen-go >/dev/null 2>&1 || go -C apps/server-go install google.golang.org/protobuf/cmd/protoc-gen-go@v1.36.12); \
		export PATH="$$GOBIN:$$PATH"; \
		protoc -I proto --go_out=apps/server-go/internal/gen --go_opt=paths=source_relative $$(find proto/console/v1 -name '*.proto'); \
	fi

## help: Show this help message
help:
	@echo "Available commands:"
	@echo "  make dev-server        - Start the backend agent server (PORT=nnnn)"
	@echo "  make dev-console       - Start the console agent as a background daemon (PORT=nnnn to set port)"
	@echo "  make dev-mobile        - Build and run the native Android app in dev mode"
	@echo "  make dev-desktop       - Start the GPUI desktop app in dev mode"
	@echo "  make package-desktop   - Package the GPUI desktop app for production (.app bundle)"
	@echo "  make build-desktop     - Build the GPUI desktop app for production"
	@echo "  make desktop-check     - Fast typecheck of the GPUI desktop app"
	@echo "  make web-check         - Typecheck the web client"
	@echo "  make web-build         - Build the web client for production"
	@echo "  make build-server      - Compile the multi-call console binary (CLI + server)"
	@echo "  make install           - Build from source, install/restart the daemon, and stage fff/cua sidecars (INSTALL_DIR=path)"
	@echo "  make build-android     - Build the native Android app for release"
	@echo "  make check             - Vet the Go server"
