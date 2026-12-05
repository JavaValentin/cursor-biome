<div align="center">

# Cursor Biome

**Cursor Biome** is a fork of [cursor-byok](https://github.com/leookun/cursor-byok) by **[Leo Kern](https://github.com/leookun)** — a local model gateway that lets Cursor use the model APIs you configure.

Forked and extended by [JavaValentin](https://github.com/JavaValentin).

[![License](https://img.shields.io/github/license/JavaValentin/cursor-biome?style=flat-square)](./LICENSE)
[![Platforms](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-lightgrey?style=flat-square)](#quick-start)

</div>

> [!NOTE]
> **Credits:** Cursor Biome is built on the excellent work of Leo Kern. The original code, design, and documentation come from [cursor-byok](https://github.com/leookun/cursor-byok) and are used under the MIT License. See [Credits & License](#credits--license) at the bottom of this file.

## About

Cursor Biome is an open-source local model gateway for Cursor, derived from cursor-byok. It runs a service on your machine that connects Cursor to the model APIs you configure, routes model requests through your own providers, and preserves Cursor Agent capabilities such as tool calling, Skills, and MCP.

You can connect OpenAI- and Anthropic-compatible services, customize endpoints, model IDs, API keys, and request parameters, and use model channels beyond the options built into the platform.

Cursor Biome is not published as a downloadable build yet. Build it from this repository; the release pipeline in `.github/workflows/release.yml` produces the packaged releases for this repository.

> [!IMPORTANT]
> Cursor Biome is free and open source, but the model APIs you connect may charge for usage. This is an independent fork and is **not affiliated with or endorsed by Cursor or its developers**. It is also not affiliated with the upstream cursor-byok project.

## What's different in this fork

- **Per-model Cursor popup options.** For every configured model you choose exactly which controls Cursor's model popup shows — Context window, Effort, Fast, Temperature, Max output tokens, and Reasoning — and which values each control offers. The server validates and normalizes the configuration, and only the options the selected protocol can actually send are published, so the popup never shows dead controls.
- **The popup options reach the Cursor request path.** They are not cosmetic. Server-side validation and normalization run when a model is saved, and Cursor's published catalog only offers the controls and values the model actually supports. A selection is then parsed from Cursor's request and carried into the run: reasoning effort and the reasoning toggle, temperature, max output tokens, and the `service_tier: fast` hint reach the outgoing provider payload in the OpenAI Chat, OpenAI Responses, and Anthropic adapters (each sending only what its protocol supports), while the context window drives Cursor's own compaction budget.
- **Near-black dark theme and a redesigned options editor.** The dark theme uses a near-black surface palette, and the popup options editor is a new UI for configuring the controls and values above per model.
- **Direct outbound requests when no proxy is configured.** Previously an outbound HTTP client could inherit the operating system's automatic proxy configuration (on Windows, WinINET/WPAD auto-discovery), which can stall each request on a discovery timeout before failing. When no proxy is configured, Cursor Biome now explicitly disables system proxy discovery so provider requests go direct; a user-configured proxy is still honored.

Everything else — the gateway, protocol adaptation, tool-call handling, session metrics, and the rest of the UI — comes from upstream cursor-byok.

## Features

- **Bring your own model channels:** Configure your own API endpoint, credentials, and model IDs.
- **Multiple API protocols:** Use OpenAI Chat, OpenAI Responses, and Anthropic-compatible APIs.
- **Model management:** Add, duplicate, edit, reorder, and batch-test multiple model configurations.
- **Configurable popup options:** Choose, per model, which Cursor popup controls appear and what values they offer.
- **Connection benchmarks:** Measure time to first token, generation speed, and inspect raw provider responses.
- **Agent workflows:** Keep tool calling, Skills, MCP, and multi-turn conversations available.
- **Session metrics:** Track token usage, cache hit rate, conversation turns, and estimated value.
- **Cross-platform:** Run on macOS, Windows, and Linux.

## Quick Start

Cursor Biome is currently built from source. You need Node.js (CI and the release workflow use Node 22), a Rust toolchain, and the platform prerequisites for Tauri and the local certificate authority.

```bash
cd apps/desktop
npm ci
npm run tauri:dev      # development build
npm run tauri:build    # production bundle
```

Then:

1. Launch Cursor Biome, open **Model Settings**, and enter the endpoint, API key, and model ID.
2. Test the model configuration. Once it passes, return to the dashboard and start the service.
3. Configure the popup options for the model if you want to change which controls Cursor shows.
4. After upgrading Cursor or configuring a model for the first time, quit Cursor completely and restart it, then start a new conversation and select the configured model.

The Dockerfile, Makefile, and workspace crates are inherited from upstream and still build the server and desktop app.

## Model Management

Model configurations support the OpenAI Chat, OpenAI Responses, and Anthropic protocols. Each model channel can independently define its context window, maximum output tokens, reasoning effort, custom headers, additional request parameters, and — new in this fork — the Cursor popup options described above.

## How It Works

```text
Cursor client
    │
    │ Agent requests and tool results
    ▼
Cursor Biome local service
    │
    │ OpenAI- / Anthropic-compatible requests
    ▼
Your model API
```

Cursor Biome handles protocol adaptation, model request forwarding, tool-call coordination, and conversation state on your machine. API keys and application settings are stored locally; requests are still sent to the model provider you configure.

## Why This Project

Many Agent products bundle their tool capabilities with a fixed set of models, subscriptions, and billing options, leaving users limited to the channels offered by the platform. cursor-byok was built to return model choice to the user; this fork keeps that goal and adds finer control over what Cursor's model popup exposes and sends.

## Development

The repository is a Cargo workspace with the server (`server/`), the Tauri desktop app (`apps/desktop/`), and supporting crates (`crates/`, `support/`).

```bash
make check             # fmt, clippy, tests, and the frontend check
make dev-desktop       # cargo + Vite desktop development
make dev-web           # server + browser frontend
```

See `AGENTS.md` for repository conventions. Contributions and issues are welcome on this fork's repository.

## Credits & License

Cursor Biome is a fork of **[cursor-byok](https://github.com/leookun/cursor-byok)** by **Leo Kern** ([@leookun](https://github.com/leookun)).

The original project is released under the MIT License. Its copyright notice and license text are preserved unchanged in [`LICENSE`](./LICENSE), as the MIT License requires. Modifications in this fork are distributed under the same MIT License.

The upstream project's documentation, user guide, community links, and issue tracker belong to the original author and are not maintained here; use this fork's repository for anything related to Cursor Biome.
