# 0013 - Consented remote provisioning over Managed SSH

Status: proposed (unreleased candidate; owner acceptance on published artifacts pending)

## Context

The existing Managed SSH check proves that an entered login can reach an
Imp relay over a temporary forward. It neither installs the relay nor needs
permission to run remote commands. Installing from a terminal is still the
published route and remains necessary for ineligible hosts or logins.

## Decision

Offer a separate server setup flow for supported, trusted Linux accounts
using noninteractive native Windows OpenSSH. Check the server read-only
first. Require the player to confirm the launcher-selected TinyFugue
executable, version, GMCP support, quote-readiness correction, working GMCP
login and known startup file. Do not select a startup path automatically.
Show the destination, exact startup path and user-level changes before
requesting an install. Setup is not a remote terminal or a general installer.

Bind the build to one server version and archive digest. Candidate builds
use the exact same-run preseeded archive; a release-mode build acquires its
paired official archive and sidecar. Verify the digest before extraction.
This ensures build pairing and integrity, not independent publisher identity.

Run only the fixed remote setup program. Under the per-user shared installer
lock, refuse existing or ambiguous installations and unsafe paths. Never
upgrade, downgrade, migrate, repair or retire a deployment, use elevated
privileges or enable lingering. Leave Direct WSS and External SSH unchanged.
The ordinary installer remains available for supported manual deployments.

Retain per-attempt evidence. Local cancellation stops waiting; it cannot
promise a remote result. Reconcile read-only and refuse another install while
an attempt is unresolved. A verified rollback requires evidence about both
restored state and durable publication, not just an absent footprint. A later
probe reports live facts and historical evidence separately; a version or
archive match in a past record is not a current installed-byte check.

## Consequences

Continue through the unchanged Managed check and explicit save. Capture
insertion or presence, current installation verification, service state,
relay health, reachability from the PC, and live gameplay are separate. The
player checks capture load order and confirms the intended character's
changing vitals. Live vitals don't attest to load order.

Host trust, authentication prompts, nonstandard startup files and recovery
can still require operator or terminal steps. See the [trust boundary](../boundaries/trust-boundary.md#managed-ssh-server-setup-candidate)
and [operator recovery guide](../../../deploy/README.md#guided-setup-recovery).
The candidate does not change the [recruitment pause or prospective acceptance gates](../../roadmap.md#298---managed-ssh-guided-server-provisioning).
