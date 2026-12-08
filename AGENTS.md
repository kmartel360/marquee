# Marquee — Agent & Contributor Instructions

This file is automatically loaded by coding agents working in this repository. Keep it concise, accurate, and actionable.

For deep architectural context, read [`ARCHITECTURE.md`](./ARCHITECTURE.md). For setup and user-facing overview, read [`README.md`](./README.md). [`SPEC.md`](./SPEC.md) is the original Phase 0 design spec and long-term vision — defer to the actual codebase and `ARCHITECTURE.md` when they differ.

---

## Quick Repo Map

- `src/` — Rust backend (`axum` 0.8, `sea-orm` 2.0, `tokio`, `rustls`-only)
- `migration/` — SeaORM migrations (must work on **both** SQLite and PostgreSQL)
- `ui/` — Vue 3 + TypeScript + Pinia + Tailwind CSS v4 + shadcn-vue (`reka-ui` + `lucide-vue-next`), built to `ui/dist/` and embedded into the Rust binary via `rust-embed`
- `tests/` — Rust integration tests (`tests/integration/main.rs` + `tests/integration/common/mod.rs` boots the router against temp SQLite + `wiremock`)
- `.github/workflows/` — CI (`ci-docker.yml`) and weekly security/DAST (`security-dast.yml`)

---

## Build, Lint & Test Commands

Run these before finishing any code change that touches the corresponding layer:

```bash
# Frontend (ui/)
npm --prefix ui run i18n:check
npm --prefix ui run typecheck
npm --prefix ui test
npm --prefix ui run build     # Required before `cargo build` / `cargo test` if ui/ changed

# Backend (Rust)
cargo clippy --all-targets -- -D warnings
cargo test
```

> **Embedded UI note:** `src/routes/mod.rs` embeds `ui/dist/` at compile time. If `ui/dist/` does not exist or is stale, run `npm --prefix ui run build` first.

---

## Hard Engineering Invariants

1. **100% `rustls` — Zero OpenSSL:** Never add crates or features that pull in OpenSSL (`native-tls`, `openssl-sys`, etc.). Keep cross-compilation clean.
2. **Dual Database Compatibility:** Every migration in `migration/src/` and every SeaORM query must work identically on **SQLite** and **PostgreSQL**. Avoid SQLite-only or Postgres-only raw SQL without explicit backend branching.
3. **Reverse Proxy & Security Hardening:**
   - Never trust `X-Forwarded-*` or Forward-Auth headers unless `proxy_context_middleware` verified the TCP peer against `TRUSTED_PROXIES`.
   - Keep `csrf_guard_middleware` enforced on cookie-authenticated `/api/v1/*` mutations. API key (`Authorization: Bearer` or `X-Api-Key`) and `/api/v3/*` Arr shims handle auth separately.
   - Encrypt all secrets stored in `settings` (or other DB tables) via `src/crypto.rs` (`ChaCha20-Poly1305`). Never log plaintext secrets, tokens, or API keys.
   - Enforce RBAC permissions (`src/auth/permissions.rs`) on all protected routes and preserve last-Admin lockout protection.
4. **No External Runtime Dependencies:** Do not introduce Redis, separate Node servers, or external proxies as hard runtime requirements.
5. **Frontend Build Performance:** Keep `lucide-vue-next` and `reka-ui` imports compatible with the direct-import transforms in `ui/vite.config.ts`.
6. **Subpath Routing (`PUBLIC_URL`):** Frontend API calls must go through `ui/src/lib/api.ts` (respecting `getBasePath()` and sending `X-Requested-With: Marquee`).
7. **Responsive & Mobile-First UI:** Before creating or modifying any view or component in `ui/src/`, read [`ui/UI_GUIDELINES.md`](./ui/UI_GUIDELINES.md). Key non-negotiables: zero horizontal overflow at `390px` (phone) and `768px` (tablet), `text-base sm:text-sm` on form inputs/selects (no iOS Safari auto-zoom), `dvh` instead of `vh`, `min-w-0` + `break-all`/`truncate` on long strings, no hover-only actions, and never pass Vue reactive proxies to `structuredClone()`.

---

## Documentation Maintenance Policy (Mandatory)

Whenever you **add, change, or delete** architecture, features, routes, migrations, configuration, UI views, or build/test workflows, you **must** update the corresponding documentation in the same change before finishing:

| What Changed | Update Required |
| :--- | :--- |
| New/removed/renamed backend module (`src/*`), route group (`src/routes/*`), API prefix, or data flow | Update [`ARCHITECTURE.md`](./ARCHITECTURE.md) (Module Map, API Surface, and/or Core Data Flows) and register public `/api/v1/*` routes in [`src/routes/openapi.rs`](./src/routes/openapi.rs) |
| New/removed SeaORM migration (`migration/src/*`) or DB entity | Update [`ARCHITECTURE.md`](./ARCHITECTURE.md) (Database Migrations list & entity count) |
| New/removed frontend route, view, store, or settings section (`ui/src/*`) | Update [`ARCHITECTURE.md`](./ARCHITECTURE.md) (Frontend table) |
| New/changed environment variable, CLI subcommand, Docker config, or user-facing feature | Update [`README.md`](./README.md) (Current Capabilities, Environment Variables, CLI, or Quick Start) |
| Changed build, lint, test, CI command, or architectural/security invariant | Update [`AGENTS.md`](./AGENTS.md) and [`README.md`](./README.md) |

### Rules for Updating Docs
- **Ground every statement in code:** Only document what is actually implemented; do not leave aspirational/unbuilt items mixed into current capabilities.
- **Keep `AGENTS.md` lean:** Stay well under 24 KB so it is always loaded in full without truncation. Put deep details in `ARCHITECTURE.md`, not here.
- **Do not rewrite `SPEC.md`** as a living architecture doc — treat it as the historical Phase 0 spec & long-term vision.
