# `just check` runs exactly what CI runs. See CONTRIBUTING.md and docs/standards.md.

set shell := ["bash", "-euo", "pipefail", "-c"]

# List the recipes.
default:
    @just --list

# Install the git hooks (pre-commit, commit-msg, pre-push), the frontend's dependencies and Playwright's browser.
setup:
    lefthook install
    npm --prefix web ci
    npm --prefix web exec -- playwright install --only-shell chromium

# The API and the frontend together: open http://localhost:5173 (Vite, proxying /api to the API at BUDGET_LISTEN).
dev:
    #!/usr/bin/env bash
    set -euo pipefail
    trap 'kill 0' EXIT
    just dev-api &
    npm --prefix web run dev

# Run the server on http://localhost:8080, with its data in ./data (git-ignored).
dev-api:
    BUDGET_DATA_DIR="${BUDGET_DATA_DIR:-data}" BUDGET_LISTEN="${BUDGET_LISTEN:-127.0.0.1:8080}" cargo run --locked --bin budget

# The app with made-up data on a free port, until it's stopped. With a script (`just demo /tmp/shots.ts`), runs that against
# it instead, for screenshots, and ends; web/scripts/demo.ts says what a script gets.
demo *script:
    npm --prefix web run build -- --logLevel warn
    cargo build --quiet --locked --bin budget
    node web/scripts/demo.ts {{script}}

# List the build output of worktrees whose PR is merged, about 5 GB each; with `--delete`, remove it. Branch names narrow it.
clean-worktrees *args:
    python3 scripts/clean-worktrees.py {{args}}

# Every check CI runs.
check: leak-guard file-rule gitleaks fmt clippy deny layering check-quiet-test test coverage sqlx-offline migrations api-contract web-typecheck web-lint web-format web-knip web-test web-coverage web-build e2e

# Every check except the app-image e2e, which CI's e2e job runs on every PR.
check-fast: leak-guard file-rule gitleaks fmt clippy deny layering check-quiet-test test coverage sqlx-offline migrations api-contract web-typecheck web-lint web-format web-knip web-test web-coverage web-build

# `check`, side by side, one line per check; a failing one shows its last lines and the full log path. For agents.
# A recipe that can't run beside another needs a line in scripts/check-quiet's `waits_for`.
check-quiet:
    scripts/check-quiet check

# `check-fast`, side by side, one line per check. For agents, before pushing.
check-quiet-fast:
    scripts/check-quiet check-fast

# Denylisted personal terms anywhere in the history, after the guard's own test.
leak-guard:
    python3 scripts/guard_test.py
    python3 scripts/guard.py leak history

# Denied file types outside fixtures/ and files over 1 MiB anywhere in the history.
file-rule:
    python3 scripts/guard.py files history

# Secrets anywhere in the history.
gitleaks:
    gitleaks git --redact --no-banner

# Rust formatting.
fmt:
    cargo fmt --all --check

# Clippy with the workspace lints, warnings denied.
clippy:
    cargo clippy --workspace --all-targets --locked -- -D warnings

# Advisories, licences, bans and duplicates, sources.
deny:
    cargo deny --locked check

# `domain` doesn't depend on axum, sqlx or tokio.
layering:
    python3 scripts/layering.py

# check-quiet runs every recipe once, prints whole lines and leaves nothing running when it's stopped.
check-quiet-test:
    python3 scripts/check_quiet_test.py

# Every Rust test.
test:
    cargo nextest run --workspace --locked

# Line coverage of `domain` at or above its floor in coverage-floors.txt, and no floor lowered.
coverage:
    python3 scripts/coverage.py rust

# The checked-in sqlx query data (.sqlx/) matches the queries and the migrations.
sqlx-offline:
    scripts/sqlx-offline.sh check

# Regenerate .sqlx/ after adding or changing a query.
sqlx-prepare:
    scripts/sqlx-offline.sh prepare

# Migrations that exist on main are unchanged; new ones are numbered after them.
migrations:
    python3 scripts/migrations.py

# The committed OpenAPI document and the frontend's generated types match the Rust API.
api-contract:
    scripts/gen-api.sh check

# Regenerate web/src/api/openapi.json and web/src/api/generated/ after changing a route or an API type.
gen-api:
    scripts/gen-api.sh write

# Rewrite the fake Actual exports in fixtures/ after changing their builder (crates/actual/src/fake.rs).
# `just test` fails while the committed ones don't match it.
fixtures:
    cargo run --quiet --locked -p actual --example fixtures -- fixtures

# Rewrite the tile icons in web/public/ after changing the mark (web/src/assets/logo/mark.svg).
icons:
    node web/scripts/icons.ts

# Frontend types, with vue-tsc.
web-typecheck:
    npm --prefix web run typecheck

# ESLint with the frontend rules and the import boundaries, warnings denied.
web-lint:
    npm --prefix web run lint

# Frontend formatting (Prettier).
web-format:
    npm --prefix web run format:check

# No unused files, exports or dependencies in the frontend.
web-knip:
    npm --prefix web run knip

# Every Vitest test.
web-test:
    npm --prefix web run test

# Line coverage of the frontend's logic at or above its floor in coverage-floors.txt, and no floor lowered.
web-coverage:
    python3 scripts/coverage.py web

# The frontend builds to web/dist.
web-build:
    npm --prefix web run build

# Playwright against the app image: compose builds it from source and starts it on a fresh volume, at http://localhost:E2E_PORT (8180),
# and a second one for the milestone smoke tests at E2E_SMOKE_PORT (8181). Beside the first, a fake SimpleFIN Bridge
# (compose.e2e.yaml) that the tests mint setup tokens from at E2E_BRIDGE_PORT (8182). A third install, with its own
# Bridge, runs milestone 2's smoke test at E2E_M2_PORT (8183) and E2E_M2_BRIDGE_PORT (8184), and a fourth milestone 3's
# at E2E_M3_PORT (8185).
# The setup test reads the setup code from its log; the profile test runs `budget reset-password` in it.
# With specs (`just e2e categories budgets`), only the main install, and on it setup.spec.ts and then each one in turn,
# without the specs playwright.config.ts puts before them: name first any whose data they need.
e2e *specs:
    #!/usr/bin/env bash
    set -euo pipefail
    specs=()
    for spec in {{specs}}; do
        spec="$(basename "$spec" .spec.ts)"
        [ -e "web/e2e/$spec.spec.ts" ] || { echo "e2e: no web/e2e/$spec.spec.ts (the smoke tests only run with all of them)" >&2; exit 1; }
        specs+=("$spec")
    done
    export BUDGET_IMAGE=saltcellar:e2e
    port="${E2E_PORT:-8180}" smoke_port="${E2E_SMOKE_PORT:-8181}" bridge_port="${E2E_BRIDGE_PORT:-8182}"
    m2_port="${E2E_M2_PORT:-8183}" m2_bridge_port="${E2E_M2_BRIDGE_PORT:-8184}"
    m3_port="${E2E_M3_PORT:-8185}"
    # The main install claims a fake SimpleFIN Bridge beside it (compose.e2e.yaml), with a throwaway key.
    app=(env BUDGET_PORT="$port" E2E_BRIDGE_PORT="$bridge_port" E2E_SECRET_KEY="$(openssl rand -base64 32)"
        docker compose -p saltcellar-e2e -f compose.yaml -f compose.e2e.yaml)
    smoke=(env BUDGET_PORT="$smoke_port" docker compose -p saltcellar-e2e-smoke)
    # Milestone 2's smoke install, with a key of its own and a fake Bridge of its own.
    m2=(env BUDGET_PORT="$m2_port" E2E_BRIDGE_PORT="$m2_bridge_port" E2E_SECRET_KEY="$(openssl rand -base64 32)"
        docker compose -p saltcellar-e2e-m2 -f compose.yaml -f compose.e2e.yaml)
    m3=(env BUDGET_PORT="$m3_port" docker compose -p saltcellar-e2e-m3)
    take_down() {
        # All four, even when one fails.
        local failed=0
        "${app[@]}" down -v || failed=$?
        "${smoke[@]}" down -v || failed=$?
        "${m2[@]}" down -v || failed=$?
        "${m3[@]}" down -v || failed=$?
        return "$failed"
    } >/dev/null 2>&1
    trap 'take_down || true' EXIT
    take_down
    "${app[@]}" build
    [ "$(docker image inspect -f '{{{{.Config.User}}' "$BUDGET_IMAGE")" = nonroot ] || { echo "e2e: the image must run as nonroot" >&2; exit 1; }
    # All four start before the first wait. Not as background jobs: Ctrl-C would take the installs down
    # while a job is still putting one up.
    "${app[@]}" up -d --no-build
    if [ "${#specs[@]}" -gt 0 ]; then
        "${app[@]}" up -d --no-build --wait
        export E2E_BASE_URL="http://localhost:$port" E2E_BRIDGE_URL="http://localhost:$bridge_port"
        export E2E_APP_LOGS="docker compose -p saltcellar-e2e logs --no-color budget" E2E_APP_EXEC="docker compose -p saltcellar-e2e exec -T budget budget"
        for spec in setup "${specs[@]}"; do
            npm --prefix web run e2e -- --no-deps "e2e/$spec.spec.ts"
        done
        exit
    fi
    "${smoke[@]}" up -d --no-build
    "${m2[@]}" up -d --no-build
    "${m3[@]}" up -d --no-build
    "${app[@]}" up -d --no-build --wait
    "${smoke[@]}" up -d --no-build --wait
    "${m2[@]}" up -d --no-build --wait
    "${m3[@]}" up -d --no-build --wait
    E2E_BASE_URL="http://localhost:$port" E2E_APP_LOGS="docker compose -p saltcellar-e2e logs --no-color budget" E2E_APP_EXEC="docker compose -p saltcellar-e2e exec -T budget budget" \
    E2E_SMOKE_BASE_URL="http://localhost:$smoke_port" E2E_SMOKE_APP_LOGS="docker compose -p saltcellar-e2e-smoke logs --no-color budget" \
    E2E_BRIDGE_URL="http://localhost:$bridge_port" \
    E2E_M2_BASE_URL="http://localhost:$m2_port" E2E_M2_APP_LOGS="docker compose -p saltcellar-e2e-m2 logs --no-color budget" \
    E2E_M2_BRIDGE_URL="http://localhost:$m2_bridge_port" \
    E2E_M3_BASE_URL="http://localhost:$m3_port" E2E_M3_APP_LOGS="docker compose -p saltcellar-e2e-m3 logs --no-color budget" \
    npm --prefix web run e2e
