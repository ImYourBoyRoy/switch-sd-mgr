# Developer checks, runnable anywhere `make` and the Rust/Node toolchains exist (for example on the
# remote build server through its `generic-make` template, so the laptop stays free).
# Not shipped; the product itself needs none of this.
#
#   make ci-fmt        format check (Rust)
#   make ci-clippy     lint with warnings as errors (Rust, all targets)
#   make ci-build      build the command line program only (for running it against a card on the server)
#   make ci-test       all Rust tests (library, binary, repository policy)
#   make ci-frontend   typecheck, lint, styles check and the front end tests
#   make ci            everything above, in that order
#   make ci-windows    compile check for the Windows target (needs the target installed)

CARGO ?= cargo
JOBS ?= 4

.PHONY: ci ci-fmt ci-check ci-build ci-clippy ci-test ci-frontend ci-windows

ci: ci-fmt ci-clippy ci-test ci-frontend

ci-fmt:
	cd src-tauri && $(CARGO) fmt --check

ci-check:
	cd src-tauri && $(CARGO) check -j $(JOBS) --all-targets

ci-build:
	cd src-tauri && $(CARGO) build -j $(JOBS) --bin switch-sd-mgr

ci-clippy:
	cd src-tauri && $(CARGO) clippy -j $(JOBS) --all-targets -- -D warnings

ci-test:
	cd src-tauri && $(CARGO) test -j $(JOBS)

ci-frontend:
	npm ci --ignore-scripts --no-audit --no-fund
	npm run lint
	npm run styles:check
	npm run test:frontend

ci-windows:
	cd src-tauri && $(CARGO) check -j $(JOBS) --lib --target x86_64-pc-windows-gnu
