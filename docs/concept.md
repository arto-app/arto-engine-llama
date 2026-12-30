# Concept

This document describes what arto-engine-llama is for and the ideas every
design decision rests on. It is rewritten in place as the concept evolves;
decisions built on it are recorded as ADRs.

## What it is

An extension of [Arto](https://github.com/arto-app/Arto), the Markdown reader,
that runs GGUF models with [llama.cpp](https://github.com/ggml-org/llama.cpp)
for Arto's Built-in lenses: translation with PLaMo, and chat. Arto starts it as
a process of its own and speaks Arto's engine protocol with it.

## Who it is for

Readers of Arto who want a lens to run on their own computer, without a model
server or an API key. Everybody else never sees it: Arto runs no model until an
engine is added.

## Principles

- **The model is a path it is given.** The engine reaches the network for
  nothing and writes no file. Finding, downloading and checking a model is
  Arto's.
- **Every machine gets an answer.** The GPU runs the model when it works, and
  the CPU does otherwise. A processor the engine cannot run on is told so, with
  the reason.
- **The likeliest answer, not a varied one.** Decoding is greedy, as it was
  when Arto ran the models in the app, so the two can be compared text by text.
- **One file, nothing beside it.** An executable holds its GPU backend, its CPU
  backend and the licenses of what it links. What the system may lack, such as
  a Vulkan loader, is not needed to start it.
- **Arto owns the reading.** The engine answers texts. Splitting a document into
  them, putting the answers back and keeping them is left to Arto.

## What it does not do

- Download a model, or look for one.
- Choose a model, or recommend one.
- Run by hand as a command-line chat or translator.
