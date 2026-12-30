# Make a release the latest only once it is complete

Status: Accepted

## Context

Arto installs an extension from its repository's latest release. The files of
a release are built after it is published, so for some minutes the latest
release would hold nothing, and adding the extension would fail.

## Decision

A release becomes the latest, the one Arto sees, only after every file is
attached to it.

## Alternatives considered

- Publish as the latest and accept the gap. Whoever adds the extension in
  those minutes meets an error, and a failed build leaves it there for all.
- Build before publishing, from a tag pushed by hand. The release would then
  start in two places, the tag and the page that publishes it.

## Consequences

- A build that fails leaves readers on the release before.
- A release is published as a pre-release, and the workflow lifts the mark.
