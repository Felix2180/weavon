# Governance

This document tells who decides what in the Weavon project, and which rules
the maintainers follow.

## Roles

- **Users** use Weavon. They report a problem in
  [GitHub Issues](https://github.com/weavon/weavon/issues) and propose an idea
  in [GitHub Discussions](https://github.com/weavon/weavon/discussions/new?category=ideas).
- **Contributors** send pull requests. Each pull request follows the
  [contributing guide](docs/CONTRIBUTING.md).
- **Maintainers** have write access to the `weavon/weavon` repository. They
  review and merge pull requests, sort issues, make releases, answer security
  reports, and apply the [code of conduct](CODE_OF_CONDUCT.md).

## Decisions

- A maintainer decides on an issue or a pull request in its own thread.
- A maintainer merges a pull request only when the merge gate of the
  [contributing guide](docs/CONTRIBUTING.md#quality-bar-and-merge-gate)
  passes.
- A decision about the architecture gets a record in
  [`docs/adr/`](docs/adr/README.md). A change that disagrees with an
  accepted record first adds a new record that replaces it.
- When the maintainers do not agree, they discuss the question in a GitHub
  Discussion. The change waits until the maintainers agree.

## Maintainer rules

- Keep the black-box rule of [`AGENTS.md`](AGENTS.md). Never read, copy, or
  translate the source code or the test files of Pandoc to write Weavon code
  or tests. The black-box runners of `AGENTS.md` can run the Pandoc tests in
  `$WEAVON_PANDOC_SRC/test` at run time.
- Run the licence scan before each merge, as the contributing guide describes.
- Get an independent review for a major change. Do not merge your own major
  change without that review. A major change adds or changes a public
  interface, a file format, a security boundary, a licence, or a release
  step. When the author and the reviewer do not agree that a change is major,
  the maintainers decide as in [Decisions](#decisions).
- Answer security reports in the times of [`SECURITY.md`](SECURITY.md).
- Make releases with the steps of the
  [contributing guide](docs/CONTRIBUTING.md#releases).
- Turn on two-factor authentication for your GitHub account.

## Become a maintainer

A contributor with a record of merged and reviewed pull requests can become a
maintainer. A current maintainer proposes the contributor, and all current
maintainers must agree.

## Stop being a maintainer

A maintainer can step down at any time. A maintainer who does no project work
for one year loses write access. The other maintainers check the activity of
each maintainer before each release and remove the write access. That person
can become a maintainer again through the same steps as a new maintainer.

## Change this document

Change this document with a pull request. All current maintainers must agree
to the change.
