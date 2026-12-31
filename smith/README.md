# Smith native tool-call spike (GUI-238)

This is an isolated Rust protocol experiment, not the installed Smith agent.
It exposes one fixed arithmetic task, with no shell, filesystem, network or
privileged tool operations. It intentionally does not fetch credentials or
make HTTP requests. It uses the existing dependency-free JSON reader.

Build and test:

    cargo test --manifest-path smith/Cargo.toml --locked --offline
    cargo build --manifest-path smith/Cargo.toml --release --locked --offline

The executable creates the first OpenAI Chat Completions request with
`smith request MODEL`. A caller may submit that JSON to the authorized provider.
Pass the actual first response bytes on stdin to `smith continue MODEL`.
This validates the single native call, computes the sum locally and emits
the follow-up request with a correlated tool result. Pass the actual follow-up
response on stdin to `smith verify` to check the final stop reason and answer.

Use only an authorized model that supports native tool calls. The provider
transport and credential exchange, including the existing main-only OIDC
configuration, are deliberately separate. Do not pass credentials to Smith
or include them in request bodies, test fixtures or logs. Live acceptance
requires both actual responses, rather than a synthetic response or a final
answer alone.

Scope excluded: production agent registration, arbitrary task execution,
provider authentication, Anthropic wire format, local model acceptance,
static musl measurement and the wider T06.10/T06.11/T06.13 Done-checks.
