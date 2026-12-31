# Smith native tool-call spikes (GUI-238 and GUI-239)

This isolated Rust protocol experiment uses the existing dependency-free JSON
reader. Its two tasks are a fixed integer addition and a fixed file demo. Both
use OpenAI Chat Completions JSON and leave transport to the caller.

Build and test:

    cargo test --manifest-path smith/Cargo.toml --locked --offline
    cargo build --manifest-path smith/Cargo.toml --release --locked --offline

## Arithmetic (GUI-238)

The executable creates the first OpenAI Chat Completions request with
`smith request MODEL`. A caller may submit that JSON to the authorized provider.
Pass the actual first response bytes on stdin to `smith continue MODEL`.
This validates the single native call, computes the sum locally and emits
the follow-up request with a correlated tool result. Pass the actual follow-up
response on stdin to `smith verify` to check the final stop reason and answer.

## File demo (GUI-239, Unix)

Start `smith file-demo MODEL` with an external relay connected to stdin and
stdout. For each of the four turns, read one flushed request line from stdout,
submit it through the authorized transport, then send one compact response JSON
object followed by LF on stdin. The response frame allows at most 128 KiB before
LF. The relay can keep stdin open after the fourth response. The first rejected
response ends the run with a nonzero exit status and no further requests.

The first three turns require a single native tool call in order: create
`hello.txt` with `hi\n`, read `hello.txt`, and replace its contents with
`hello from Smith\n`. The fourth response must be exactly `done`. All operations
use a private temporary directory, which the harness cleans up on exit. The
harness checks the file's identity and exact bytes after each operation and
again after the final response.

Standard output carries only request JSON. Standard error records the accepted
operations, byte checks, response model comparison and round-trip wait measured
from the flushed request to receipt of the complete response frame. The timing
includes the relay and any provider work. The response model comparison records
whether the reported model matches the requested model, without printing the
reported identifier. The summary labels provider provenance as unverified.

The tests drive the same harness with synthetic responses. A passing test or
local summary verifies the protocol and file operations. Live acceptance
requires four actual responses through the separately authorized main-only
transport, with provenance established there. This PR does not run that live
exchange.

## Transport and scope

Use only an authorized model that supports native tool calls. The provider
transport and credential exchange, including the existing main-only OIDC
configuration, are deliberately separate. Do not pass credentials to Smith
or include them in request bodies, test fixtures or logs. Arithmetic live
acceptance requires both actual responses.

Scope excluded: production agent registration, arbitrary task execution,
provider authentication, Anthropic wire format, local model acceptance,
static musl measurement and the wider T06.10/T06.11/T06.13 Done-checks.
