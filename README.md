<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/brand/logo-dark.png">
    <img alt="Rang OS" src="docs/assets/brand/logo-light.png" width="400">
  </picture>
</h1>

<p align="center"><strong>An agent-first Linux distribution built on Alpine Linux.</strong></p>

<p align="center">
  <a href="https://rang-os.readthedocs.io/en/latest/"><img alt="Documentation" src="https://readthedocs.org/projects/rang-os/badge/?version=latest"></a>
  <a href="https://github.com/gdassori/rangos/actions/workflows/vm.yml"><img alt="CI" src="https://github.com/gdassori/rangos/actions/workflows/vm.yml/badge.svg?branch=main"></a>
  <a href="LICENSE"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-blue.svg"></a>
</p>

<p align="center">
  <a href="https://rang-os.readthedocs.io/en/latest/getting-started.html">Get started</a> ·
  <a href="https://rang-os.readthedocs.io/en/latest/">Documentation</a> ·
  <a href="https://rang-os.readthedocs.io/en/latest/architecture.html">Architecture</a> ·
  <a href="https://gdassori.github.io/rangos/">Live test reports</a>
</p>

## Built for humans and agents

Keep your shell, choose your agent, and turn command-line tools into task-oriented interfaces.

- `rang` — system management, launcher and agent integration.
- `ao` — software from Alpine, Debian boxes and developer toolchains.
- `vw` — declarative, agent-friendly views over command-line tools.

Rang OS (codename **Betta**) uses a conventional encrypted Alpine installation, reproducible images and an optional Wayland desktop.

## Try it

Rang OS is in early development. Start in a disposable x86-64 UEFI virtual machine; installation erases the selected disk.

Build the default live ISO from a checkout with Docker and KVM:

```sh
TEST_IMAGE=0 ./build.sh all
```

Follow the [getting started guide](https://rang-os.readthedocs.io/en/latest/getting-started.html) to boot and install `out/rangos.iso`. The guide also covers image variants and separate, non-distributable development test images.

## Explore and contribute

[User handbook](https://rang-os.readthedocs.io/en/latest/handbook.html) · [Agents](https://rang-os.readthedocs.io/en/latest/agents.html) · [Command reference](https://rang-os.readthedocs.io/en/latest/reference.html) · [Writing views](https://rang-os.readthedocs.io/en/latest/views.html) · [Contributing](https://rang-os.readthedocs.io/en/latest/contributing.html)

See [versions and channels](docs/versions.md) for the release policy. The [design and task plan](plan/) tracks work in progress. Licensed under [Apache-2.0](LICENSE); see the [brand-use policy](TRADEMARK.md).
