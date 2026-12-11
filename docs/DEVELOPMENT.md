# Development & Release

> **English** · [简体中文](DEVELOPMENT.zh-CN.md)

For contributors: directory layout, test matrix, evaluation, releases, and known boundaries.

> Back to [README](../README.md) · Architecture: [ARCHITECTURE.md](ARCHITECTURE.md)

---

## 1. Directory Layout

```text
opensay/
├── config.schema.json          # Authoritative config contract (JSON Schema 2020-12)
├── core/                       # Pure Rust core, zero GUI / network dependencies
│   ├── src/
│   │   ├── config.rs           # Config types / validation / key obfuscation / pairing code
│   │   ├── providers.rs        # Provider presets (local + third-party)
│   │   ├── prompt.rs           # Scoring and chat prompts
│   │   ├── scoring.rs          # Score parsing + verdict
│   │   ├── state.rs            # Practice state machine
│   │   ├── asr.rs / tts.rs     # Voice ports and requests
│   │   └── session.rs / export.rs
│   └── tests/integration.rs
├── model/                      # OpenAI-compatible client
│   ├── src/
│   │   ├── client.rs           # score (non-streaming) / chat_stream (streaming/fallback)
│   │   ├── request.rs          # DTOs and URL normalization
│   │   ├── sse.rs              # Incremental SSE parsing
│   │   ├── retry.rs            # Backoff retry
│   │   ├── tts.rs / asr.rs     # Third-party TTS / ASR
│   │   └── error.rs
│   └── tests/http.rs           # Local fake server, verifies the real request path
├── store/                      # SQLite persistence adapter
│   ├── src/sqlite.rs           # sessions / turns / messages / scores
│   └── tests/sqlite.rs
├── app/                        # Actor: sole owner of practice state
│   ├── src/actor.rs            # CoachActor + CoachHandle (mpsc serialization)
│   ├── src/service.rs          # CoachService: orchestrates the model and the Actor
│   └── tests/
├── eval/                       # Gold-set regression CLI
│   ├── src/{dataset,scorer,runner,report}.rs
│   └── tests/eval.rs
├── cli/                        # opensay line mode (non-interactive / pipes)
│   └── src/commands.rs         # Slash command parsing + rendering + unit tests
├── src-tauri/                  # Tauri v2 integration layer (thin shell)
│   ├── src/{main,lib,commands}.rs
│   ├── src/lan_server.rs       # Read-only LAN server
│   └── tests/lan_sync_e2e.rs   # Real TCP end-to-end
├── frontend/                   # Desktop UI
│   └── src/
│       ├── app.ts              # UI and flow
│       ├── bridge.ts           # Thin wrapper over commands / events
│       ├── types/              # Config and command return types
│       ├── state/              # Scoring and state-machine mirror
│       ├── tts/browser.ts      # Browser speech
│       └── asr/                # Browser recognition + MediaRecorder
├── examples/                   # Configs / gold sets / multi-model manifests
├── scripts/                    # Install, build, parity check, Phase 0 measurement
└── docs/                       # Architecture, config, features, development docs
```

**Design principle: business rules exist in exactly one place.** The Rust core is the only implementation; Tauri only forwards, and the frontend mirror only guarantees type and timing consistency. Any rule change must land in `core/`.

---

## 2. Environment Requirements

- Rust stable (`rustup`);
- Node.js 20+;
- Tauri system dependencies:
  - macOS: Xcode command line tools;
  - Linux: `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`, `xdg-utils`, `libssl-dev`;
  - Windows: WebView2 (usually bundled with Win10+).

---

## 3. Build

```bash
# Desktop
./scripts/build-desktop.sh --check
./scripts/build-desktop.sh
./scripts/build-desktop.sh --no-bundle

# CLI
cargo build --release -p opensay-cli
```

Build the frontend separately:

```bash
npm --prefix frontend ci
npm --prefix frontend run check   # tsc --noEmit
npm --prefix frontend run build   # vite build
```

**The lock file must be generated with npm 10** (the version bundled with the
Node 20 image CI uses). npm 11 writes the other-platform esbuild optional
dependencies as `"extraneous": true`; npm 10 then treats them as regular
dependencies and fails `npm ci` with `EBADPLATFORM`:

```bash
cd frontend && npx --yes npm@10 install --package-lock-only
```

After changing dependencies, regenerate `frontend/package-lock.json` — otherwise
both CI and the release workflow fail at "Install frontend dependencies".

---

## 4. Test Matrix

```bash
cd core  && cargo test --offline   # 73: 68 unit + 5 integration
cd model && cargo test --offline   # 34: 23 unit + 11 integration
cd store && cargo test --offline   # 21: persistence / restore / search / ordering / mistakes notebook
cd app   && cargo test --offline   # 22: Actor serialization / session management / failure undo / rollback
cd eval  && cargo test --offline   #  9: statistics / variance / expectation checks
cd cli   && cargo test --offline   # 13: command parsing / list / history / trace rendering
cd src-tauri && cargo test         #  9: 3 unit + 6 LAN end-to-end
```

Integration tests use local fake servers / local TCP and do not depend on the internet.

### Three-Surface Feature Parity

```bash
node scripts/check-parity.mjs
```

Checks whether the Tauri command registry, frontend bridge methods, and CLI slash commands cover the same set of capabilities, and whether the TypeScript type mirrors (config / state machine / scoring) match the Rust `core` structs and enums (15 structs + 8 enums). When adding a command, capability, or mirrored field, extend `scripts/check-parity.mjs` as well, otherwise CI will fail.

---

## 5. Gold-Set Regression and Model Selection

`opensay-eval` answers "after changing the prompt / switching models, is scoring still stable?"

```bash
cd eval

# Deterministic stub: no model or network needed, for CI smoke tests
cargo run --offline -- --gold ../examples/goldset.example.json --stub

# Fixed replay: verifies variance and verdict logic
cargo run --offline -- --gold ../examples/goldset.example.json --fixture fixtures.json

# Real model
cargo run --offline -- --gold ../examples/goldset.example.json --config config.json --json-out report.json
```

Verdict rules:

- `expect_total`: the mean score deviation must be within `tolerance`;
- `expect_verdict`: the majority verdict must agree;
- standard deviation above `--stability`: judged unstable.

Exit codes: `0` pass, `1` fail, `2` argument / IO error; can be wired directly into CI.

### Multi-Model Comparison (Phase 0)

```bash
python3 scripts/measure_scoring.py \
  --matrix examples/model-matrix.example.json \
  --out out/phase0
```

Runs the same gold set against each candidate model and produces `REPORT.md` (comparison table + conclusion). Decision criteria are in [PHASE0-MEASUREMENT.md](PHASE0-MEASUREMENT.md):

- standard deviation ≤ 3 and pass rate ≥ 90% → usable locally;
- 3–5 and ≥ 80% → usable locally, but requires fixed low temperature + few-shot;
- otherwise → switch scoring to remote; local handles chat only.

---

## 6. Release

The single source of truth for the version number is `src-tauri/tauri.conf.json`; the tag must match it.

```bash
# 1. Update the version in src-tauri/tauri.conf.json
# 2. Commit, then tag and push
git tag v0.3.0
git push origin v0.3.0
```

After pushing a `v*` tag, [release.yml](../.github/workflows/release.yml) runs in parallel on macOS / Windows / Linux:

1. Run `node scripts/check-parity.mjs`;
2. Verify that the tag matches the version in `tauri.conf.json`;
3. Build the frontend and the Tauri installers;
4. Create a GitHub Release and upload dmg, msi / setup.exe, AppImage / deb.

You can also manually trigger the `Release` workflow on the Actions page and fill in the tag.

Installers are unsigned by default:

- macOS requires right-click "Open" or `xattr -cr` on first launch;
- on Windows SmartScreen, choose "Run anyway";
- Linux AppImage requires `chmod +x`.

If you need macOS signing / notarization, configure the Apple certificate and account information in the repository Secrets, and enable the corresponding environment variables in the workflow build step.

### iOS (TestFlight / App Store)

The `ios` job in [release.yml](../.github/workflows/release.yml) builds an IPA on every `v*` tag. It degrades gracefully: without signing secrets it still produces an archive (useful for catching white-screen / permission issues), and only signs, exports and uploads when the corresponding secrets are present.

Config files: `src-tauri/tauri.ios.conf.json` (bundle id `app.opensay.desktop.ios`) and `src-tauri/Info.ios.plist` (`NSMicrophoneUsageDescription` — required for voice input; iOS kills the app without it).

Repository Secrets required, in the order they become necessary:

| Secret | Where to get it | Used for |
|---|---|---|
| `IOS_APPLE_CERTIFICATE` | Apple Developer → Certificates → Apple Distribution (`.p12`, base64) | codesign the archive |
| `APPLE_CERTIFICATE_PASSWORD` | password set when exporting the `.p12` | import into keychain |
| `APPLE_KEYCHAIN_PASSWORD` | any random string you choose | ephemeral CI keychain |
| `APPLE_TEAM_ID` | Apple Developer membership → Team ID | `DEVELOPMENT_TEAM`, export plist |
| `IOS_PROVISIONING_PROFILE` | App Store Connect → App ID + App Store profile (`.mobileprovision`, base64) | `PROVISIONING_PROFILE` |
| `APP_STORE_CONNECT_API_KEY` | App Store Connect → Users & Access → API Key (`.p8`, base64) | upload IPA |
| `APP_STORE_CONNECT_KEY_ID` | same API Key page | altool `--apiKey` |
| `APP_STORE_CONNECT_ISSUER` | same API Key page | altool `--apiIssuer` |

Generate base64: `base64 -i certificate.p12 | tr -d '\n'` (macOS).

Export the `.p12` with legacy algorithms — macOS `security import` cannot read the
PBES2/PBKDF2 files that OpenSSL 3+ produces by default:

```bash
openssl pkcs12 -export -legacy -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1 \
  -out certificate.p12 -inkey key.pem -in certificate.cer -passout pass:YOUR_PASSWORD
```

Five gotchas from the field, all handled in the workflow:

- The large app icon (`AppIcon-512@2x.png`) must have no alpha channel or App Store rejects the binary (error 90717). It is stored flattened in `src-tauri/icons/ios/`; the workflow fails fast if it ever regains alpha.
- Every *other* iOS icon must be RGBA, because Tauri's `generate_context!` macro validates the icon color type and panics on RGB: `icon .../AppIcon-20x20@1x.png is not RGBA`. The two rules are complementary — opaque content, alpha channel present, except for the 1024 icon. The workflow checks both directions.
- No macOS build artifacts may end up inside the iOS bundle. `bundle.resources` in the base config carries `icons/Assets.car`, a macOS asset catalog (Platform `macosx`); the iOS build injects it into `gen/apple/assets/`, Xcode copies that directory into the `.app` as a folder reference, and App Store Connect rejects the binary with ITMS-90562 ("Invalid Bundle ... one of the nested bundles is built for a platform which is different from the main bundle platform"). The iOS config overrides it with `"resources": []` — in a JSON merge patch an array replaces the base map wholesale — and the workflow inspects the platform of every `Assets.car` inside the archive and fails on anything that is not ios.
- The Rust entry point needs `#[cfg_attr(mobile, tauri::mobile_entry_point)]` on `run()`. Without it the static library exports no `start_app` symbol and Tauri aborts the archive with "does not include required runtime symbols".
- The workflow invokes the Tauri CLI through `node <cli>/tauri.js` rather than `npx tauri`. `npx` makes the CLI bake `npx tauri ios xcode-script` into Xcode's "Build Rust Code" phase, whose working directory is `src-tauri/gen/apple` — no `package.json`, no `node_modules`, so `npx` always fails there. Calling `node` directly makes the CLI embed an absolute node path plus a CLI path relative to `gen/apple`, which resolves from any working directory.

`CFBundleVersion` (the build number) and `CFBundleShortVersionString` (the marketing version) are different things: the first comes from `bundle.iOS.bundleVersion`, the second from `version`. Re-shipping the same marketing version requires a higher build number, otherwise App Store Connect rejects the duplicate build number.

`Info.plist` must be verified inside the generated `.xcarchive`, not only the repo source — otherwise a missing permission slips through to TestFlight. The workflow checks the archived `.app/Info.plist` before export.

Local verification before spending a tag (requires Xcode; the CLI is installed globally):

```bash
npm install --global @tauri-apps/cli@^2
node "$(npm root -g)/@tauri-apps/cli/tauri.js" ios build --target aarch64 \
  --config src-tauri/tauri.ios.conf.json --ci --archive-only
```

Note that Tauri runs `xcodebuild` with `-quiet`, so the archive step prints only
`** ARCHIVE FAILED **` — the underlying reason is in the job log above it, or
re-run `xcodebuild` without `-quiet` locally to see the full message.

---

## 7. Known Boundaries

- Installers are unsigned by default; before official distribution, configure macOS signing / notarization and Windows code signing.
- Key obfuscation provides no integrity protection, only protection against plaintext; the master key is currently read from `master.key` / `OPENSAY_MASTER_KEY`, and production should use the system keychain.
- Browser ASR / TTS depends on WebView capabilities; when unsupported, they fall back to the HTTP engines respectively.
- `edge` TTS is not yet implemented (requires a WebSocket client).
- The frontend is not yet wired to a test runner; `tsc` + `vite build` + Rust tests are the current acceptance baseline.
