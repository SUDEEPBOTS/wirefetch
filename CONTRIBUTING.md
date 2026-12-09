# Contributing to yuki-turbo

We welcome contributions to `yuki-turbo`!

## Development Setup

1. Install [Rust](https://rustup.rs/) (`stable`) and Node.js (`>= 18`).
2. Clone the repository and build locally:

```bash
git clone https://github.com/SUDEEPBOTS/yuki-turbo.git
cd yuki-turbo
cargo test --workspace
npm run build
npm test
```

## Coding Standards

- Keep `crates/yuki-turbo-core` focused purely on networking, pooling, DNS resolution, range chunking, caching, and payload validation.
- Run `cargo fmt --all` and `cargo clippy --workspace --all-targets -- -D warnings` before opening a pull request.
- Never commit API keys, cookies, or credentials. Always read secrets from environment variables (e.g., `YUKI_API_KEY`).
