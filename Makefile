.PHONY: help build test goldens fmt fmt-check clippy deny structure standards-check docs-check docs-index feature-board plugin-check ci-fast ci-lint ci install update-plugins clean cleanup-branches

CARGO ?= cargo
# Every build uses the committed Cargo.lock as is; a stale lock fails instead
# of being rewritten (STD-05 R23).
LOCKED := --locked
BINARY := formation
INSTALL_BIN_DIR ?= $(HOME)/.cargo/bin
# `make goldens UPDATE=1` rewrites the golden files instead of comparing.
UPDATE ?=
# `STANDARDS_STRICT=1` makes a missing docs/standards/ a failure (CI sets it).
STANDARDS_STRICT ?=
# GitHub Actions sets CI=true. There a missing gate tool fails the gate;
# locally it warns and skips or falls back (see docs/development.md).
CI ?=
# `make cleanup-branches CONFIRM=1` passes `--confirm` to remove selected
# worktrees and branches; default is a dry run.
CONFIRM ?=

# $(call missing_tool,<tool>,<what it provides>): fail under CI, else warn.
define missing_tool
	if [ "$(CI)" = "true" ]; then \
		echo "error: $(1) is not installed; CI requires it for $(2)." >&2; exit 1; \
	fi; \
	echo "warning: $(1) not installed; continuing without $(2) (CI requires it)." >&2; \
	echo "         install: cargo install $(1) --locked" >&2
endef

# $(call stale_nextest,<what it provides>): the installed nextest is older
# than .config/nextest.toml's nextest-version (the `required`/`installed`
# shell variables must be set first). Fail under CI, else warn and let the
# caller fall back to plain `cargo test` (see docs/development.md).
define stale_nextest
	if [ "$(CI)" = "true" ]; then \
		echo "error: cargo-nextest $${installed} is older than the required $${required} (.config/nextest.toml); CI requires it for $(1)." >&2; exit 1; \
	fi; \
	echo "warning: cargo-nextest $${installed} is older than the required $${required} (.config/nextest.toml); falling back to plain cargo test for $(1)." >&2; \
	echo "         update with: cargo nextest self update" >&2
endef

help:
	@echo "formation make targets"
	@echo ""
	@echo "  make ci-fast          Format, structure (builds the import check), docs and standards"
	@echo "  make ci-lint          clippy -D warnings (lib/bins + all-targets) + cargo-deny (skipped locally if not installed)"
	@echo "  make test             All tests (nextest when installed, else cargo test) + doctests"
	@echo "  make goldens          Compare --help and output goldens with the built binary"
	@echo "  make goldens UPDATE=1 Regenerate goldens after an intended surface change"
	@echo "  make structure        Layering, guard and singular-name checks (STD-12 R1)"
	@echo "  make standards-check  Vendored standards and shared Rust layout checks (sh docs/standards/check.sh)"
	@echo "  make feature-board    Regenerate the design feature board"
	@echo "  make docs-index       Regenerate docs/INDEX.md from document summaries"
	@echo "  make ci               Everything above; what CI runs"
	@echo "  make plugin-check     Validate the Claude plugin (claude plugin validate plugin); needs the claude program, run locally before a release"
	@echo "  make update-plugins   Install Formation and refresh its Claude, Codex, and Antigravity plugins; reports Codex hook trust"
	@echo "  make cleanup-branches  List every worktree and local branch except the primary and invoking checkouts, main, agent-main and their checked-out branches; CONFIRM=1 saves uncommitted and ignored files, build output excepted, and force-removes them; do not run on a host where an Orbit drain is in progress (DESTRUCTIVE)"
	@echo "  make build | fmt | install | clean"

build:
	$(CARGO) build --workspace $(LOCKED)

# ---------------------------------------------------------------------------
# Gates
# ---------------------------------------------------------------------------

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all -- --check

# Structure checks: dependency direction (STD-02 R1-R6), unit-test
# module reachability (STD-02 R19), terminal/stream ownership (STD-01 R17),
# and singular Rust names (STD-12 R1). Repository Rust layout runs once via
# standards-check (sh docs/standards/check.sh).
structure:
	python3 -I .github/test_ci_docs.py
	python3 -I scripts/test-report-codex-hook-trust.py
	bash scripts/test-cleanup-branches.sh
	bash scripts/test-ci-read.sh
	bash scripts/test-record-check.sh
	bash scripts/test-nextest.sh
	bash scripts/test-ci-docs-only.sh
	bash scripts/test-ci-lint.sh
	bash scripts/test-verify-release-ci.sh
	bash scripts/test-ci-test-cost.sh
	bash scripts/test-release.sh
	bash scripts/test-update-plugins.sh
	./scripts/check-architecture-map.sh
	./scripts/check-dependency-direction.sh
	$(CARGO) test -p $(BINARY) --test dependency_direction $(LOCKED)
	./scripts/check-test-modules.sh
	./scripts/check-test-processes.sh
	bash scripts/test-check-test-processes.sh
	./scripts/check-terminal-guard.sh
	python3 -I scripts/test-check-source-style.py
	python3 -I scripts/check-source-style.py names
	sh scripts/check-private-task-ids.sh

# `--all-targets` unifies dev-dependencies, so formation-core compiles there
# only with `fixture-clock` (enabled by the CLI's dev-dependencies); the
# shipped `build`/`install`/release configuration has no such feature. Lint
# `--lib --bins` first so the default configuration is checked too.
clippy:
	$(CARGO) clippy --workspace --lib --bins $(LOCKED) -- -D warnings
	$(CARGO) clippy --workspace --all-targets $(LOCKED) -- -D warnings

# Supply chain (STD-02 R23, STD-05 R23/R24): advisories, licenses, sources.
# CI starts from a fresh DB so an incomplete cached checkout cannot poison it.
# This directory name is cargo-deny 0.19.9's hash of the default RustSec URL.
# Cloning explicitly also exposes Git errors that cargo-deny can otherwise mask.
deny:
	@set -e; if $(CARGO) deny --version >/dev/null 2>&1; then \
		advisory_db="$${CARGO_HOME:-$$HOME/.cargo}/advisory-dbs"; \
		parent="$$advisory_db"; \
		while [ ! -e "$$parent" ] && [ ! -L "$$parent" ]; do parent=$$(dirname "$$parent"); done; \
		if [ "$(CI)" = "true" ]; then \
			mkdir -p target/cargo-deny; \
			dir=$$(mktemp -d target/cargo-deny/ci.XXXXXXXX); \
			trap 'rm -rf "$$dir"' EXIT; \
			db_path="$$dir/advisory-dbs"; \
			mkdir -p "$$db_path"; \
			git clone https://github.com/RustSec/advisory-db "$$db_path/advisory-db-3157b0e258782691" || { \
				echo "error: could not clone the RustSec advisory database" >&2; exit 1; \
			}; \
			awk -v db="$$db_path" '{print} /^\[advisories\]$$/ {print "db-path = \"" db "\""}' deny.toml > "$$dir/config.toml"; \
			$(CARGO) deny check --config "$$dir/config.toml"; \
		elif [ -d "$$parent" ] && [ -w "$$parent" ] && [ -x "$$parent" ] \
			&& { [ ! -e "$$advisory_db/db.lock" ] || [ -w "$$advisory_db/db.lock" ]; }; then \
			$(CARGO) deny check; \
		else \
			mkdir -p target/cargo-deny; \
			config=$$(mktemp target/cargo-deny/config.XXXXXXXX); \
			trap 'rm "$$config"' EXIT; \
			awk '{print} /^\[advisories\]$$/ {print "db-path = \"target/cargo-deny/advisory-dbs\""}' deny.toml > "$$config"; \
			$(CARGO) deny check --config "$$config"; \
		fi; \
	else \
		$(call missing_tool,cargo-deny,the supply-chain check); \
	fi

# nextest enforces per-test timeouts (.config/nextest.toml, STD-03 R21/R22)
# and fails a selection that matches no test (STD-04 R10); plain cargo test
# does neither, so the fallback says so. nextest does not run doctests, so
# they are a second leg; the store crate carries at least one (STD-04 R14).
# nextest is used only when it meets .config/nextest.toml's nextest-version
# (scripts/nextest-probe.sh classifies it); a missing or stale nextest falls
# back to plain `cargo test`, with a warning that names the required version.
# Any other probe failure, such as a config that does not parse, stops the
# target (STD-02 R26) instead of running without the configured safeguards.
test:
	@set -e; \
	required=$$(sed -n 's/^nextest-version *= *"\([^"]*\)".*/\1/p' .config/nextest.toml); \
	state=$$(CARGO="$(CARGO)" bash scripts/nextest-probe.sh); \
	case "$$state" in \
	ready) \
		$(CARGO) nextest run --workspace --all-targets $(LOCKED) --no-tests=fail ;; \
	stale\ *) \
		installed=$${state#stale }; \
		$(call stale_nextest,per-test timeouts and the zero-test check); \
		$(CARGO) test --workspace --all-targets $(LOCKED) ;; \
	*) \
		$(call missing_tool,cargo-nextest,per-test timeouts and the zero-test check); \
		$(CARGO) test --workspace --all-targets $(LOCKED) ;; \
	esac
	$(CARGO) test --workspace --doc $(LOCKED)

# Goldens of the shipped surface (STD-01 R24): captured from the built binary.
goldens:
	@set -e; \
	required=$$(sed -n 's/^nextest-version *= *"\([^"]*\)".*/\1/p' .config/nextest.toml); \
	state=$$(CARGO="$(CARGO)" bash scripts/nextest-probe.sh); \
	case "$$state" in \
	ready) \
		UPDATE_GOLDENS=$(if $(UPDATE),1,0) $(CARGO) nextest run -p $(BINARY) --test goldens --test request -E 'binary(goldens) | test(request_routing_golden)' $(LOCKED) --no-tests=fail ;; \
	*) \
		case "$$state" in \
		stale\ *) \
			installed=$${state#stale }; \
			$(call stale_nextest,the zero-test check) ;; \
		*) \
			$(call missing_tool,cargo-nextest,the zero-test check) ;; \
		esac; \
		UPDATE_GOLDENS=$(if $(UPDATE),1,0) $(CARGO) test -p $(BINARY) --test goldens $(LOCKED); \
		UPDATE_GOLDENS=$(if $(UPDATE),1,0) $(CARGO) test -p $(BINARY) --test request $(LOCKED) request_routing_golden ;; \
	esac

# The standards this repo adopted are vendored under docs/standards/ by
# `canon sync`, from the set declared in canon.toml. Until then this warns and
# passes, so a fresh copy of the template builds; with STANDARDS_STRICT=1 (set
# in CI) a missing vendor fails.
standards-check:
	@if [ -f docs/standards/check.sh ]; then \
		sh docs/standards/check.sh; \
	elif [ "$(STANDARDS_STRICT)" = "1" ]; then \
		echo "error: standards not vendored yet (no docs/standards/check.sh)." >&2; \
		echo "       from the repository root: canon fetch && canon sync" >&2; \
		exit 1; \
	else \
		echo "warning: standards not vendored yet (no docs/standards/check.sh); skipping." >&2; \
		echo "         from the repository root: canon fetch && canon sync" >&2; \
	fi

docs-check:
	python3 -B -I scripts/test-check-doc-frontmatter.py
	python3 -B scripts/check-doc-frontmatter.py
	python3 -B scripts/check-readme.py
	python3 -B -I scripts/test-check-skill.py
	python3 -B scripts/check-skill.py
	python3 -B scripts/check-request-routing-docs.py
	python3 -B -I scripts/test-check-usage-contracts.py
	python3 -B scripts/check-usage-contracts.py
	python3 -B -I scripts/test-check-doc-prose.py
	python3 -B scripts/check-doc-prose.py
	python3 -B scripts/generate-feature-board.py --check
	python3 -B scripts/generate-docs-index.py --check

docs-index:
	python3 -B scripts/generate-docs-index.py

feature-board:
	python3 -B scripts/generate-feature-board.py

# The Claude plugin check needs the Claude Code program, so it runs locally
# before a release and is no CI requirement; without the program it fails.
plugin-check:
	@if ! command -v claude >/dev/null 2>&1; then \
		echo "error: 'claude plugin validate plugin' needs the Claude Code program (claude), which is not on PATH." >&2; \
		echo "       install Claude Code, then rerun: make plugin-check" >&2; \
		exit 1; \
	fi; \
	claude plugin validate plugin

ci-fast: fmt-check structure standards-check docs-check
	sh scripts/test-standards-recovery.sh
	sh scripts/test-canon-agent-context.sh

# Clippy runs before the dependency policy. Independent prerequisites would let
# `make -j` start cargo-deny beside a Clippy pass, so the two run as recipe
# lines of one target, which Make runs in order under any job count.
ci-lint:
	$(MAKE) clippy
	$(MAKE) deny

# Full pass. Keep aligned with .github/workflows/ci.yml.
ci: ci-fast ci-lint test goldens

# ---------------------------------------------------------------------------
# Install
# ---------------------------------------------------------------------------

install:
	$(CARGO) build --release --bin $(BINARY) $(LOCKED)
	install -d "$(INSTALL_BIN_DIR)"
	install -m 755 target/release/$(BINARY) "$(INSTALL_BIN_DIR)/$(BINARY)"
	@set -eu; \
	install_dir="$(INSTALL_BIN_DIR)"; \
	destination="$$install_dir/$(BINARY)"; \
	resolved=$$(command -v "$(BINARY)" 2>/dev/null || true); \
	if [ -z "$$resolved" ] || [ ! "$$resolved" -ef "$$destination" ]; then \
		if [ -n "$$resolved" ]; then \
			printf 'warning: %s on PATH resolves to %s instead of %s (shadowed).\n' "$(BINARY)" "$$resolved" "$$destination" >&2; \
		else \
			printf 'warning: %s was installed to %s, which is not on PATH.\n' "$(BINARY)" "$$destination" >&2; \
		fi; \
		export LC_ALL=C; \
		case "$$install_dir" in \
			*[!a-zA-Z0-9/._+@\ -]*) \
				display_dir=$$(printf '%s' "$$install_dir" | tr -c '[:print:]' '?'); \
				printf 'Use the full path or reinstall in a directory on PATH (%s).\n' "$$display_dir" >&2 ;; \
			*) \
				printf 'Run this command to use this installation in your current shell:\n' >&2; \
				printf '  export PATH=%s%s%s"$${PATH:+:$$PATH}"\n' "'" "$$install_dir" "'" >&2 ;; \
		esac; \
	fi

update-plugins: install
	@set -eu; \
	updated=0; \
	if command -v codex >/dev/null 2>&1; then \
		codex plugin marketplace add "$$PWD"; \
		codex plugin add formation@formation-local; \
		python3 -I scripts/report-codex-hook-trust.py; \
		updated=1; \
	else \
		echo "Skipping Codex plugin update (codex is not on PATH)."; \
	fi; \
	if command -v claude >/dev/null 2>&1; then \
		plugin_id="formation@formation-local"; \
		marketplace_name="formation-local"; \
		claude_dir="$${CLAUDE_CONFIG_DIR:-$$HOME/.claude}"; \
		installed_plugins="$$claude_dir/plugins/installed_plugins.json"; \
		checkout_sha=$$(git rev-parse HEAD); \
		marketplaces=$$(claude plugin marketplace list --json); \
		marketplace_present=$$(printf '%s\n' "$$marketplaces" | jq -r --arg name "$$marketplace_name" 'any(.[]; .name == $$name)'); \
		if [ "$$marketplace_present" = "true" ]; then \
			claude plugin marketplace update "$$marketplace_name"; \
		else \
			claude plugin marketplace add "$$PWD"; \
		fi; \
		plugins=$$(claude plugin list --json); \
		plugin_present=$$(printf '%s\n' "$$plugins" | jq -r --arg id "$$plugin_id" 'any(.[]; .id == $$id and .scope == "user")'); \
		if [ "$$plugin_present" = "true" ]; then \
			claude plugin update "$$plugin_id" --scope user; \
			installed_sha=$$(jq -r --arg id "$$plugin_id" '[.plugins[$$id][]? | select(.scope == "user") | .gitCommitSha // empty][0] // empty' "$$installed_plugins"); \
			if [ "$$installed_sha" != "$$checkout_sha" ]; then \
				echo "Claude plugin update left gitCommitSha at '$$installed_sha'; reinstalling from this checkout." >&2; \
				claude plugin uninstall "$$plugin_id" --scope user --keep-data; \
				claude plugin install formation --marketplace "$$PWD" --scope user; \
			fi; \
		else \
			claude plugin install formation --marketplace "$$PWD" --scope user; \
		fi; \
		plugin_record=$$(jq -c --arg id "$$plugin_id" '[.plugins[$$id][]? | select(.scope == "user")][0] // null' "$$installed_plugins"); \
		if [ "$$plugin_record" = "null" ]; then echo "error: Claude did not record $$plugin_id in user scope." >&2; exit 1; fi; \
		installed_sha=$$(printf '%s\n' "$$plugin_record" | jq -r '.gitCommitSha // empty'); \
		if [ "$$installed_sha" != "$$checkout_sha" ]; then echo "error: Claude plugin gitCommitSha is '$$installed_sha', expected checkout HEAD '$$checkout_sha'." >&2; exit 1; fi; \
		plugin_path=$$(printf '%s\n' "$$plugin_record" | jq -r '.installPath // empty'); \
		if [ -z "$$plugin_path" ] || [ ! -f "$$plugin_path/hooks/claude.json" ]; then echo "error: Claude plugin cache is missing hooks/claude.json." >&2; exit 1; fi; \
		updated=1; \
	else \
		echo "Skipping Claude Code plugin update (claude is not on PATH)."; \
	fi; \
	if command -v agy >/dev/null 2>&1; then \
		agy plugin install "$$PWD/plugin"; \
		updated=1; \
	else \
		echo "Skipping Antigravity plugin install (agy is not on PATH)."; \
	fi; \
	if [ "$$updated" -eq 0 ]; then \
		echo "error: none of codex, claude, or agy is on PATH; install at least one supported client CLI first." >&2; \
		exit 1; \
	fi

clean:
	$(CARGO) clean

# Destructive with CONFIRM=1: discards in-progress task branches and worktrees (uncommitted work is saved as patches first).
cleanup-branches:
ifeq ($(CONFIRM),1)
	./scripts/cleanup-branches.sh --confirm
else
	./scripts/cleanup-branches.sh
endif
