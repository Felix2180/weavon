# 0009. Scope guard

Status. Accepted. Recorded on 2026-12-09. The list of products does not depend on another record. The interfaces that it names as examples come from 0001, 0002 and 0004, which are proposed.

## Context

Weavon reads, converts, checks and changes documents. Many requests ask for a larger product around those jobs. Each such product brings its own large code base, its own dependencies and its own security risks. A clear list of what Weavon does not build lets a contributor and a reviewer close such a request with one link.

## Decision

Weavon does not build these products.

1. A WYSIWYG editor (an editor that shows the document as it prints while the user types).
2. An embedded JavaScript browser engine.
3. A framework that trains machine learning models.
4. Embedded calls to a large language model (LLM) or to an embedding model.
5. Chat with your documents.
6. A document management system.
7. A hosted e-signature service.
8. A Turing-complete layout language (a layout language in which a document can run any program).

A request for one of these products gets a reply with a link to this record. Weavon can give such a product an interface instead, for example a command of [0001](0001-commands.md), a hook of [0004](0004-seams.md), or the chunks of [0002](0002-locators.md).

## Reasons

- Each item is a product of its own size, and other projects build it.
- An embedded browser engine or a Turing-complete layout language would run untrusted programs inside a converter. A document converter must stop at its limits on each input.
- Embedded model calls and chat need network access, keys and a model provider. A conversion must give the same output with no network.
- A hosted service needs servers, accounts and storage. Weavon is a program and a library.
- Weavon serves these products better as a dependency. Its locators, chunks, structured output and signatures are the inputs that such products need.

## Rejected options

- **Decide each request on its own.** Each discussion would start again, and the decisions could differ.
- **Build a small version of each product.** A small version of an editor or a chat tool still brings its dependencies and its risks into Weavon.
- **Optional features behind Cargo features.** The code would still need tests, reviews and security fixes in this repository.
