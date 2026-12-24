# Developer checks, runnable anywhere `make` and the Rust/Node toolchains exist (for example on the
# remote build server through its `generic-make` template, so the laptop stays free).
# Not shipped; the product itself needs none of this.
#
#   make ci-fmt        format check (Rust)
#   make ci-clippy     lint with warnings as errors (Rust, all targets)
#   make ci-build      build the command line program only (for running it against a card on the server)
#   make ci-test       all Rust tests (library, binary, repository policy)
#   make ci-frontend   typecheck, lint, styles check and the front end tests
#   make ci-labs      the lab scenarios on generated cards with the fake sources (no network, no hardware)
#   make ci            everything above, in that order
#   make lab-real LABEL=SWITCHTEST ITEM=<app id> [YES=1]   the lab scenarios on a REAL test card (laptop only; see docs/TESTING.md)
#   make ci-windows    compile check for the Windows target (needs the target installed)
#   make portable-linux build and verify one Linux portable artifact (no test suites)
#   make windows-cli   cross-build the command line program for Windows (GNU target) to run against a card on a Windows guest
#   make cli-release   release build of the command line program (fast hashing) to fetch and run against a real card on the laptop

CARGO ?= cargo
JOBS ?= 4

.PHONY: ci ci-fmt ci-check ci-build ci-clippy ci-test ci-labs ci-frontend ci-windows windows-cli cli-release portable-linux lab-real

ci: ci-fmt ci-clippy ci-test ci-labs ci-frontend

ci-fmt:
	cd src-tauri && $(CARGO) fmt --check

ci-check:
	cd src-tauri && $(CARGO) check -j $(JOBS) --all-targets

ci-build:
	cd src-tauri && $(CARGO) build -j $(JOBS) --bin switch-sd-mgr

ci-clippy:
	cd src-tauri && $(CARGO) clippy -j $(JOBS) --all-targets --locked --keep-going -- -W clippy::pedantic -D warnings

ci-test:
	cd src-tauri && $(CARGO) test -j $(JOBS)

# Every lab scenario on generated cards, through the real command line. The cards, the saved reports and the data folders live under
# src-tauri/target/lab-ci (build output, git-ignored); a generated card from an earlier run is reused (it is put back to its baseline).
# (it waits for ci-test: the binary is built there, and a parallel make must not build everything twice at once)
ci-labs: ci-test
	cd src-tauri && HOME=$(CURDIR)/src-tauri/target/lab-ci XDG_DATA_HOME=$(CURDIR)/src-tauri/target/lab-ci/data XDG_CACHE_HOME=$(CURDIR)/src-tauri/target/lab-ci/cache \
	  $(CARGO) run -j $(JOBS) --bin switch-sd-mgr -- lab-run all --dir $(CURDIR)/src-tauri/target/lab-ci/cards --fake-sources

# A real test card, by label. Without YES=1 it only prints what it would write. Never the main card (the code refuses it).
lab-real:
	@test -n "$(LABEL)" || { echo "name the test card: make lab-real LABEL=SWITCHTEST ITEM=<app id>"; exit 2; }
	@test -n "$(ITEM)" || { echo "name the app to install and update: make lab-real LABEL=$(LABEL) ITEM=<app id>"; exit 2; }
	cd src-tauri && $(CARGO) run -j $(JOBS) --bin switch-sd-mgr -- lab-run $(or $(SCENARIO),all) --target "card:$(LABEL)" --real --item "$(ITEM)" $(if $(YES),--yes,)

ci-frontend:
	npm ci --ignore-scripts --no-audit --no-fund
	npm run lint
	npm run styles:check
	npm run test:frontend

ci-windows:
	cd src-tauri && $(CARGO) check -j $(JOBS) --lib --target x86_64-pc-windows-gnu

windows-cli:
	cd src-tauri && $(CARGO) build -j $(JOBS) --release --target x86_64-pc-windows-gnu --bin switch-sd-mgr

cli-release:
	cd src-tauri && $(CARGO) build -j $(JOBS) --release --bin switch-sd-mgr

portable-linux:
	bash scripts/build-linux-portable.sh
