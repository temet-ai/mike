---
name: rust-type-driven-design
description: "Guides Rust type system usage for correctness and API safety. Use when designing data models, choosing between enums and structs, implementing the builder or typestate or newtype pattern, deciding generics vs trait objects, or making illegal states unrepresentable. Covers ownership idioms, Cow, interior mutability, PhantomData, sealed traits."
---

# Rust Type-Driven Design

## Overview

Encode correctness into the type system so invalid states cannot compile. This skill covers the patterns and decision matrices for leveraging Rust's type system -- enums, newtypes, typestate, builders, generics, interior mutability, and ownership idioms -- to eliminate runtime validation in favor of compile-time guarantees.

## Table of Contents

- [Enums as State Machines](#enums-as-state-machines)
- [Newtype Pattern](#newtype-pattern)
- [Typestate Pattern](#typestate-pattern)
- [Builder Pattern](#builder-pattern)
- [Generics vs Trait Objects](#generics-vs-trait-objects)
- [Interior Mutability](#interior-mutability)
- [Cow and String Ownership](#cow-and-string-ownership)
- [Sealed Traits](#sealed-traits)
- [Anti-Patterns](#anti-patterns)

## Enums as State Machines

Prefer enums over structs-with-string-fields for any value that can be in one of several states. Enums give you exhaustive `match` -- adding a variant produces compile errors at every unhandled site, which is the fastest way to find code that needs updating.

Each variant carries only the data relevant to that state. This eliminates the "field is `Option` because it only exists in some states" problem.

When the set of variants is closed (owned by your crate, known at compile time), use enums. When the set is open (external code adds new types), use traits.

See `references/type-pattern-examples.md#enum-state-machine` for a full `ConnectionState` example.

## Newtype Pattern

Wrap primitives in single-field structs to create distinct types: `RequestId(u64)` and `UserId(u64)` cannot be accidentally swapped at call sites.

Rules:

- Keep the inner field **private** so the representation can change later
- Expose access via methods (`as_u64()`, `as_str()`)
- Derive `Debug`, `Clone`, `Copy`, `PartialEq`, `Eq`, `Hash` as needed
- Implement `Display` and `From`/`Into` for ergonomic conversions
- Derive `Serialize`/`Deserialize` for API boundaries

See `references/type-pattern-examples.md#newtype-pattern` for the full pattern.

## Typestate Pattern

Encode state transitions in the type system using `PhantomData<State>` so that only valid operations are callable on a given state.

**When to use:** Few states (2-4) with linear transitions. The type system enforces the protocol -- calling `.process()` on an unverified request won't compile.

**When not to use:** Many states, complex branching, or states determined at runtime. Use a runtime enum instead.

The consuming pattern is key: `verify(self) -> Result<Request<Verified>, E>` takes ownership, preventing use of the old state after transition.

See `references/type-pattern-examples.md#typestate-pattern` for the `Request<Unverified>` / `Request<Verified>` example.

## Builder Pattern

Use builders for structs with 4+ fields, especially when some are optional and some require validation.

Rules:

- `build()` returns `Result`, never panics
- Each setter takes `mut self` and returns `Self` for chaining
- Required fields are `Option` in the builder, validated in `build()`
- Provide sensible defaults for optional fields

For structs with many fields, use the `bon` crate (v3+, 2025) which generates builders via `#[derive(bon::Builder)]` with zero runtime cost. Write manual builders only when you need custom validation logic in setters.

See `references/type-pattern-examples.md#builder-pattern` for the manual builder example.

## Generics vs Trait Objects

| Factor                               | Generics                  | `dyn Trait` |
| ------------------------------------ | ------------------------- | ----------- |
| Types known at compile time          | Preferred                 | --          |
| Heterogeneous collection             | --                        | Required    |
| Hot path / tight loop                | Preferred (monomorphized) | --          |
| Plugin / extensibility boundary      | --                        | Preferred   |
| Binary size with many concrete types | --                        | Preferred   |

Start concrete. Add generics only when you have a second type that needs the same function. If you reach 3+ trait bounds on a function, reconsider whether concrete types would be clearer. The compiler's error messages degrade rapidly as generics nest.

The two-implementation rule: do not extract a trait until you have a second implementation. Exception: testing I/O boundaries -- but prefer wiremock integration tests over mock traits when possible.

## Interior Mutability

| Scenario                                    | Use                       |
| ------------------------------------------- | ------------------------- |
| Single-threaded, no async                   | `RefCell<T>`              |
| Multi-threaded, brief exclusive access      | `tokio::sync::Mutex<T>`   |
| Multi-threaded, many readers / rare writers | `tokio::sync::RwLock<T>`  |
| Atomically updated counter or flag          | `AtomicU64`, `AtomicBool` |
| Lock-free concurrent map                    | `dashmap::DashMap<K, V>`  |

Hard rules:

- If you find yourself reaching for `Arc<Mutex<T>>` as a first solution, reconsider the design -- channels or ownership transfer are usually better

## Cow and String Ownership

### `&str` vs `String` Decision Matrix

| Situation                         | Use                    |
| --------------------------------- | ---------------------- |
| Function takes string, only reads | `&str`                 |
| Function needs to own the string  | `String`               |
| Struct field, always owned        | `String`               |
| Struct field, sometimes borrowed  | `Cow<'a, str>`         |
| Key in HashMap                    | `String` or `Arc<str>` |
| Format string, error message      | `&'static str`         |

**General rule:** Accept `&str`, store `String`.

### Cow for Conditional Allocation

Use `Cow<'_, str>` (or `Cow<'_, [u8]>`) when a function sometimes modifies its input and sometimes passes it through unchanged. This avoids allocating in the common pass-through case.

Ideal for: header normalization, path cleaning, string sanitization in hot paths where most values need no modification.

See `references/type-pattern-examples.md#cow-for-conditional-allocation` for the `normalize_path` example.

## Sealed Traits

Prevent external crates from implementing your trait by requiring a private supertrait. This gives you the freedom to add methods with default implementations in future versions without a breaking change.

Use when: you own the trait and want a closed set of implementations (similar to enums for types, sealed traits for behavior).

Pattern: private module containing `trait Sealed {}`, public trait requires `: private::Sealed`, only your crate's types implement both.

See `references/type-pattern-examples.md#sealed-traits` for the full pattern.

## Anti-Patterns

**Struct with string-typed state field.** A `state: String` or `status: String` field means no compiler help -- typos compile, invalid transitions compile, and every consumer needs runtime validation. Use an enum.

**Struct with boolean flags instead of enum.** Two bools create 4 states; if only 2-3 are valid, use an enum with named variants. Three bools create 8 states. The invalid combinations will cause bugs.

**Trait for one implementation.** Do not extract a trait until you have a second consumer. A trait with one impl is pure indirection that makes code harder to navigate. Start concrete.

**Generic parameter explosion.** If a struct has `<A, B, C, D, E>` type parameters, the design needs rethinking. Each generic parameter multiplies cognitive load and worsens compiler errors. Concrete types produce better diagnostics.

**`Option` fields for state-dependent data.** If `stream` is `Some` only when the connection is active, that's a sign the data should be carried by an enum variant, not stored as `Option` on a flat struct.

**`Arc<Mutex<T>>` as first instinct.** This is usually a sign of shared-mutable-state thinking from other languages. Prefer message passing (`mpsc`, `crossbeam`), ownership transfer, or restructured data flow. Reach for `Arc<Mutex<T>>` only after considering alternatives.

## References

- `references/type-pattern-examples.md` -- Full code examples for every pattern in this skill
