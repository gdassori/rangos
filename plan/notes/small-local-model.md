# Research note: a small local model that knows Rang OS natively

Status: idea, post-1.0 research. Recorded 2026-12-25 at the user's request (ruling 1.33).
Nothing here is a decision for v1.0; the only planned work is the task suite T10.16.

## The idea

Rang OS controls the operating system, the agent (`smith`), its tools and the environment the
agent works in. That makes a different target possible: a small local model (1-3B parameters)
that, inside the closed world of Rang OS, operates as reliably as a much larger general model.

Two techniques could get there, and they are independent:

- **Ternary backbone.** Weights restricted to -1, 0, +1 (about 1.6 bits each). In the linear
  layers a matrix product becomes sums and differences of activations; multiplications remain in
  the per-tensor scale, in attention (both operands are activations), in normalisation and in
  softmax. The main gain on a laptop is memory: a 3B backbone is about 600 MB.
- **Engram memory.** A large lookup table indexed by a hash of the last n tokens; the selected row
  goes through a projection and a gate (ordinary multiplications) and is added to the hidden
  state. Each token reads only a few rows, so the table can hold billions of parameters, cheap per
  token and mappable from disk. It can be added to a model that is already trained: the backbone
  stays frozen, the table, projection and gate are trained, and a zero-initialised output
  projection makes the starting model behave exactly like the original.

## Three kinds of knowledge, three mechanisms

| Knowledge | Mechanism |
|---|---|
| How to reason, plan and carry out an operation | Backbone |
| How Rang OS works: commands, `ao`, `vw` grammar, `smith` tools, conventions, common errors and fixes | Engram memory and/or a LoRA adapter |
| The machine's current state: installed packages, services, configuration | Tools and deterministic queries (already the design: `ao`, `rang`, the command database) |

Memory is not a database: what can be queried (package versions, service state) is queried, never
learned.

## A possible shape on disk

```
/usr/share/<product>/ai/
  backbone.gguf
  adapters/smith.lora
  memory/{linux,alpine,rang,views}.engram
```

Memory files versioned with the distribution. A custom runtime would be needed, and whether
modules trained separately combine is an open question to test, not an assumption.

## The edge Rang OS has

The OS can be shaped to be easy for a small model: a small operating vocabulary, regular command
syntax, structured errors, predictable output, few tokens per operation. The QEMU harness gives an
unlimited, reproducible and automatically checked source of training and evaluation tasks, and CI
can measure all of it.

## Order of work

1. **T10.16**: a suite of about 1,000 Rang OS tasks run in QEMU and checked automatically. Useful
   on its own: it measures `smith` with any backend today.
2. Baselines on the same suite: original small backbone, + LoRA, + engram memory, + both.
3. Only then the ternary backbone, so each technique's contribution is measured separately.
4. Target to test, not to assume: a 1-3B local model with operating reliability on the suite
   comparable to a 14-32B general model.

## Limits

- A large table initialised at random needs a lot of data to become useful; sparse access makes
  each read cheap, not the learning.
- Training a backbone or a large memory needs GPUs and data: a research project of its own.
- Leads not verified yet (check before relying on them): published results of engram modules
  added to small pretrained models in a narrow domain, a PEFT-style engram library, and a method
  that builds the memory offline from a larger teacher model's internal representations.
