# konto: task runner (https://just.systems)
#
# `just` on its own lists every recipe.

set shell := ["bash", "-uc"]

# Keep in sync with `rust-version` in Cargo.toml.
msrv := "1.96"

# 📋 List all recipes
default:
    @just --list

# ✅ Everything CI runs, in CI order
ci: fmt-check lint purity boundary test perf wasm web site deny doc
    @echo "✅ all checks passed"

# 🎨 Format the workspace
fmt:
    cargo fmt --all

# 🎨 Fail if anything is unformatted
fmt-check:
    cargo fmt --all --check

# 🔍 Clippy, warnings as errors
lint:
    cargo clippy --workspace --all-targets --all-features -- -D warnings

# A bill from two years ago is answered by replaying it exactly as it was
# composed. That holds only while the domain crates take time, ids and keys as
# arguments. This greps our source; `clippy.toml` holds the same line as lints.
#
# 🧊 Enforce the "no I/O, no clock" promise of the domain crates
purity:
    #!/usr/bin/env bash
    set -uo pipefail
    fail=0
    for dir in crates/*/src; do
        # The command line and the service toolkit are shells around the pure crates, as
        # kontod is: they read files, the environment, the network and the clock.
        case "$dir" in crates/konto/src|crates/konto-service/src) continue ;; esac
        hits="$(grep -rn --include='*.rs' -E \
            'SystemTime::now|Instant::now|OffsetDateTime::now|std::(fs|env|net|process)|\bunsafe\b|\bf(32|64)\b' \
            "$dir" 2>/dev/null | grep -vE ':[[:space:]]*(///|//!|//)' || true)"
        if [ -n "$hits" ]; then
            echo "❌ $dir reached for ambient state:" >&2
            echo "$hits" >&2
            fail=1
        fi
    done
    [ "$fail" -eq 0 ] && echo "🧊 pure: no clock, no I/O, no float, no unsafe in the domain crates"
    exit "$fail"

# konto never builds against an engine, and an engine never against konto: they
# meet through role contracts at runtime, so either side can be replaced.
#
# 🧱 No engine crate in the dependency graph
boundary:
    #!/usr/bin/env bash
    set -uo pipefail
    cargo metadata --format-version 1 --locked >/dev/null
    hits="$(grep -E '^name = "(mako|telco|emob)(-[a-z0-9-]+)?"$' Cargo.lock || true)"
    if [ -n "$hits" ]; then
        echo "❌ an engine crate is in konto's graph:" >&2
        echo "$hits" >&2
        exit 1
    fi
    # Published crates know no umbrella: profiles, URNs and the umbrella's name stay in
    # kontod (publish = false).
    names="$(grep -rnE '@1\b|urn:open-utility-stack|Open Utility Stack' \
        crates/konto-core/src crates/konto-bill/src crates/konto-collect/src \
        crates/konto-ledger/src crates/konto-render/src crates/konto/src \
        crates/konto-events/src crates/konto-service/src crates/konto-service/examples || true)"
    if [ -n "$names" ]; then
        echo "❌ a published crate names the umbrella:" >&2
        echo "$names" >&2
        exit 1
    fi
    echo "🧱 boundary: no engine crate in the graph, no umbrella name in a published crate"

# 🧪 Every test, and the service example end to end
test:
    cargo test --workspace --all-features
    cargo run -q -p konto-service --example dunning_letters

# The time budgets, measured on optimised code: a debug build on a busy machine says
# nothing about them.
#
# ⏱️  Check the time budgets
perf:
    cargo test --release -q -p konto-bill -p konto-collect -p konto-ledger -p kontod -- --exact \
        thousand_charges_are_instant a_thousand_claims_across_ten_contracts_are_instant \
        a_thousand_charges_and_a_hundred_payments_are_fast a_thousand_charges_are_delivered_and_sealed_quickly \
        a_run_of_a_thousand_accounts_is_quick

# The customer recomputes a bill in the browser with the same code konto sealed it
# with, so the domain crates must build for WebAssembly.
#
# 🌐 Build the domain crates for the browser
wasm:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build -p konto-core -p konto-bill -p konto-collect --target wasm32-unknown-unknown
    cargo build -p konto-wasm --target wasm32-unknown-unknown --profile wasm
    if command -v node >/dev/null; then
        bill="$(mktemp)"; trap 'rm -f "$bill"' EXIT
        cargo run -q -p konto -- example > "$bill"
        node web/konto-wasm/smoke.mjs target/wasm32-unknown-unknown/wasm/konto_wasm.wasm "$bill"
    fi

# The Kundenportal's packages, installed when the lockfile changed.
[private]
web-deps:
    #!/usr/bin/env bash
    set -euo pipefail
    cd web
    if [ ! -f node_modules/.package-lock.json ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
        npm ci --no-audit --no-fund
    fi

# The Kundenportal (React, Tailwind, Vite): types, Biome, the guards (no HTML sink, exact
# versions), Vitest, the build, the size budget and the drift from mako's tokens.
#
# 🧩 Check the Kundenportal
web: web-deps
    cd web && npm run check

# The account screen in the browser: household data of two companies, the built portal and
# the recompute module, on 127.0.0.1. Opens nothing; the links are printed.
#
# 🖥️  Run the sandbox
portal: wasm web-deps
    cd web && npm run build
    cargo run -q -p kontod --example sandbox

# The portal in Chromium against the sandbox, with a virtual authenticator and axe
# (web/e2e/portal.ts).
#
# 🧭 Check the portal in a browser
portal-check: wasm web-deps
    #!/usr/bin/env bash
    set -euo pipefail
    (cd web && npm run build -- --logLevel error && npx playwright install chromium >/dev/null)
    cargo build -q -p kontod --example sandbox
    log="$(mktemp)"
    target/debug/examples/sandbox > "$log" &
    sandbox=$!
    trap 'kill $sandbox 2>/dev/null; rm -f "$log"' EXIT
    for _ in $(seq 1 100); do curl -sf -o /dev/null http://127.0.0.1:8080/health && break; sleep 0.1; done
    invitation="$(sed -n 's/.*#invitation=//p' "$log")"
    second="$(sed -n 's/.*hinzufügen“: //p' "$log")"
    cd web && node e2e/portal.ts http://localhost:8080 "$invitation" "$second"

# The site's generated files: the live bill of the start page from the household example,
# the bill demo and the recompute module, the OpenAPI document, llms.txt and Markdown copies.
#
# 🌐 Prepare the site's generated files
site-assets: wasm web-deps
    #!/usr/bin/env bash
    set -euo pipefail
    demo=site/static/demo
    (cd web && npm run build -- --logLevel error)
    rm -rf "$demo/assets"
    mkdir -p "$demo"
    # The bill demo is the portal build's second page; the start page frames it.
    cp -R web/dist/assets web/dist/demo.html target/wasm32-unknown-unknown/wasm/konto_wasm.wasm "$demo/"
    cargo build -q -p konto
    konto=target/debug/konto
    "$konto" example > "$demo/sealed.json"
    # What kontod answers for a bill: the bill with konto's own verdict.
    digest="$(cargo run -q -p kontod --example digest -- Europe/Berlin < "$demo/sealed.json")"
    "$konto" check "$demo/sealed.json" --json | python3 -c 'import json,sys; v=json.load(sys.stdin); v["bill"]=json.load(open(sys.argv[1])); v["digest"]=sys.argv[2]; print(json.dumps(v))' "$demo/sealed.json" "$digest" > "$demo/bill.json"
    "$konto" render "$demo/sealed.json" --format pdf --output "$demo/rechnung.pdf"
    "$konto" render "$demo/sealed.json" --format cii --output "$demo/rechnung.xml"
    rm "$demo/sealed.json"
    cp services/kontod/openapi.json site/static/openapi.json
    python3 site/markdown.py

# 🌐 Build the site into target/site and check its links ($KONTO_SITE_BASE_URL sets the address)
site: site-assets
    #!/usr/bin/env bash
    set -euo pipefail
    set --
    if [[ -n ${KONTO_SITE_BASE_URL:-} ]]; then set -- --base-url "$KONTO_SITE_BASE_URL"; fi
    zola --root site check --skip-external-links
    zola --root site build "$@" --output-dir "{{justfile_directory()}}/target/site" --force

# 🌐 Serve the site with live reload on http://127.0.0.1:1111
site-serve: site-assets
    zola --root site serve

# kontod's money path on a throwaway PostgreSQL in Docker (CI runs the same test).
#
# 🐘 Test the service on PostgreSQL
test-db:
    #!/usr/bin/env bash
    set -euo pipefail
    docker rm -f konto-test-pg >/dev/null 2>&1 || true
    # Docker picks a free local port, so another project's database never blocks this one.
    docker run -d --name konto-test-pg -p 127.0.0.1::5432 -e POSTGRES_PASSWORD=konto postgres:17 >/dev/null
    trap 'docker rm -f konto-test-pg >/dev/null' EXIT
    port="$(docker port konto-test-pg 5432/tcp | head -1 | sed 's/.*://')"
    until docker exec konto-test-pg pg_isready -U postgres >/dev/null 2>&1; do sleep 1; done
    KONTO_TEST_POSTGRES="postgres://postgres:konto@127.0.0.1:$port/postgres" cargo test -p kontod --test postgres --test signin --test settings --test creditors --test oidc --test engines --test sites --test payouts

# Sign-in with a real OpenID Connect provider: Keycloak in a container with konto's realm,
# driven through its login form (services/kontod/tests/keycloak.rs).
#
# 🔑 Check sign-in against Keycloak
test-idp:
    #!/usr/bin/env bash
    set -euo pipefail
    docker rm -f konto-test-keycloak >/dev/null 2>&1 || true
    docker run -d --name konto-test-keycloak -p 127.0.0.1::8080 \
      -e KC_BOOTSTRAP_ADMIN_USERNAME=admin -e KC_BOOTSTRAP_ADMIN_PASSWORD=admin \
      -v "$PWD/services/kontod/tests/keycloak:/opt/keycloak/data/import:ro" \
      quay.io/keycloak/keycloak:26.6 start-dev --import-realm >/dev/null
    trap 'docker rm -f konto-test-keycloak >/dev/null' EXIT
    port="$(docker port konto-test-keycloak 8080/tcp | head -1 | sed 's/.*://')"
    for _ in $(seq 1 120); do curl -sf -o /dev/null "http://127.0.0.1:$port/realms/konto/.well-known/openid-configuration" && break; sleep 1; done
    KONTO_TEST_KEYCLOAK="http://127.0.0.1:$port" cargo test -p kontod --test keycloak

# 📜 Licences, advisories and sources
deny:
    cargo deny check

# 📚 Docs, warnings as errors
doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features

# 🦀 Build on the MSRV
msrv:
    cargo +{{ msrv }} check --workspace --all-features
