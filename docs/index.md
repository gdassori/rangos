# Rang OS

<section class="rang-hero" aria-label="About Rang OS">
  <img class="rang-raft rang-raft--dark" src="assets/raft-dark.svg" alt="" aria-hidden="true">
  <img class="rang-raft rang-raft--light" src="assets/raft-light.svg" alt="" aria-hidden="true">
  <div class="rang-hero-copy">
    <h2>Rang OS. The smart OS.</h2>
    <p>A small Linux for developers. Keep your shell, choose your agent, and turn command-line tools into task-oriented interfaces. Rang OS (Betta) starts from an Alpine base and a conventional encrypted installation.</p>
    <div class="rang-actions">
      <a class="rang-button rang-button--primary" href="getting-started.html">Get started</a>
      <a class="rang-button" href="architecture.html">Explore the architecture</a>
    </div>
  </div>
</section>

## Find your way

<div class="rang-grid">
  <article class="rang-card">
    <h3><a href="handbook.html">Everyday use</a></h3>
    <p>Find applications, manage software, work in the launcher and customize your session.</p>
  </article>
  <article class="rang-card">
    <h3><a href="agents.html">Configure an agent</a></h3>
    <p>Choose, check and start an agent; define your own command-line integration.</p>
  </article>
  <article class="rang-card">
    <h3><a href="reference.html">Command reference</a></h3>
    <p>Find the responsibilities and command interfaces of rang, ao and vw.</p>
  </article>
  <article class="rang-card">
    <h3><a href="views.html">Write a view</a></h3>
    <p>Build task-oriented interfaces using the view grammar and command catalogue.</p>
  </article>
  <article class="rang-card">
    <h3><a href="administration.html">Administer the system</a></h3>
    <p>Manage configuration, backups, recovery and trust.</p>
  </article>
  <article class="rang-card">
    <h3><a href="building-documentation.html">Contribute to the documentation</a></h3>
    <p>Build this book, verify your changes and request independent review.</p>
  </article>
</div>

## Choose your environment

| Live image | Intended environment |
| --- | --- |
| `core-vm` | Virtual machines and automated tests |
| `core-hw` | Laptop-oriented system without a graphical session |
| `desktop` | Live image with a Wayland session (an installed system can have it too: a choice of the installer, from any of the three) |

<div class="rang-note" role="note"><p><strong>Start in a virtual machine.</strong> Rang OS is in development. A development build is not a released or certified system. Installation erases the selected disk; back up important data before using real hardware.</p></div>

Prefer a different look? See [theme and UI scale](theme.md). If an installed system needs repair, follow the [recovery guide](recovery.md).

## Version and trust

Read [versions and channels](versions.md) to distinguish development builds from
releases. The [telemetry policy](telemetry.md) separates privacy commitments from
implemented behavior. Maintainers can find the release and signing runbooks in
the sidebar.

The design and task plan describe intended behavior, not a guarantee that every
feature is implemented. Use the help output of your installed commands and
the repository's current test evidence when in doubt.
