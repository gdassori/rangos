# Rang OS

<section class="rang-hero" aria-label="About Rang OS">
  <img class="rang-fin rang-fin--dark" src="assets/fin-dark.svg" alt="" aria-hidden="true">
  <img class="rang-fin rang-fin--light" src="assets/fin-light.svg" alt="" aria-hidden="true">
  <div class="rang-hero-copy">
    <h2>An agent-first Linux system</h2>
    <p>Keep your shell, choose your agent, and turn command-line tools into task-oriented interfaces. Rang OS (Betta) starts from a small Alpine base and a conventional encrypted installation.</p>
    <div class="rang-actions">
      <a class="rang-button rang-button--primary" href="https://github.com/gdassori/rangos#build-and-run">Build and boot</a>
      <a class="rang-button" href="architecture.html">Explore the architecture</a>
    </div>
  </div>
</section>

## Find your way

<div class="rang-grid">
  <article class="rang-card">
    <h3><a href="agents.html">Configure an agent</a></h3>
    <p>Choose, check and start an agent; define your own command-line integration.</p>
  </article>
  <article class="rang-card">
    <h3><a href="theme.html">Make the system yours</a></h3>
    <p>Manage your theme, UI scale and motion preferences.</p>
  </article>
  <article class="rang-card">
    <h3><a href="recovery.html">Recover a machine</a></h3>
    <p>Repair an installed system from the live medium, with careful recovery steps.</p>
  </article>
  <article class="rang-card">
    <h3><a href="building-documentation.html">Contribute to the project</a></h3>
    <p>Build this book, verify your changes and request independent review.</p>
  </article>
</div>

## Choose your environment

| Live image | Intended environment |
| --- | --- |
| `core-vm` | Virtual machines and automated tests |
| `core-hw` | Laptop-oriented system without a graphical session |
| `desktop` | Live image with a Wayland session; installed desktop was not yet available at the foundation review |

<div class="rang-note" role="note"><p><strong>Start in a virtual machine.</strong> Rang OS is in development. A development build is not a released or certified system. Installation erases the selected disk; back up important data before using real hardware.</p></div>

## Version and trust

Read [versions and channels](versions.md) to distinguish development builds from
releases. The [telemetry policy](telemetry.md) separates privacy commitments from
implemented behavior. Maintainers can find the release and signing runbooks in
the sidebar.

The design and task plan describe intended behavior, not a guarantee that every
feature is implemented. Use the help output of your installed commands and
the repository's current test evidence when in doubt.
