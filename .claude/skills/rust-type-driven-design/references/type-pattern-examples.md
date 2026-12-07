---
description: Code examples for type-driven design patterns in Rust -- builder, typestate, enum state machines, Cow, extension traits, sealed traits.
---

# Type Pattern Examples

## Table of Contents

- [Builder Pattern](#builder-pattern)
- [Typestate Pattern](#typestate-pattern)
- [Enum State Machine](#enum-state-machine)
- [Cow for Conditional Allocation](#cow-for-conditional-allocation)
- [Extension Traits](#extension-traits)
- [Sealed Traits](#sealed-traits)
- [Newtype Pattern](#newtype-pattern)

---

## Builder Pattern

`build()` returns `Result`, not panics. Each setter consumes and returns `self` for chaining.

```rust
pub struct ServerConfigBuilder {
    addr: Option<SocketAddr>,
    max_connections: usize,
    timeout: Duration,
}

impl ServerConfigBuilder {
    pub fn new() -> Self {
        Self {
            addr: None,
            max_connections: 100,
            timeout: Duration::from_secs(30),
        }
    }

    pub fn addr(mut self, addr: SocketAddr) -> Self {
        self.addr = Some(addr);
        self
    }

    pub fn max_connections(mut self, n: usize) -> Self {
        self.max_connections = n;
        self
    }

    pub fn build(self) -> Result<ServerConfig, ConfigError> {
        Ok(ServerConfig {
            addr: self.addr.ok_or(ConfigError::MissingAddr)?,
            max_connections: self.max_connections,
            timeout: self.timeout,
        })
    }
}
```

For structs with many fields, the `bon` crate (v3+, 2025) generates builders with zero runtime cost via `#[derive(bon::Builder)]`.

## Typestate Pattern

Encode state transitions so only valid operations compile. Use `PhantomData` as a zero-cost type tag.

```rust
use std::marker::PhantomData;

pub struct Unverified;
pub struct Verified;

pub struct Request<State = Unverified> {
    body: Vec<u8>,
    headers: HeaderMap,
    _state: PhantomData<State>,
}

impl Request<Unverified> {
    pub fn new(body: Vec<u8>, headers: HeaderMap) -> Self {
        Self { body, headers, _state: PhantomData }
    }

    /// Consume unverified request, return verified on success.
    pub fn verify(self, key: &[u8]) -> Result<Request<Verified>, VerifyError> {
        validate_signature(&self.body, &self.headers, key)?;
        Ok(Request {
            body: self.body,
            headers: self.headers,
            _state: PhantomData,
        })
    }
}

impl Request<Verified> {
    /// Only callable on verified requests -- unverified won't compile.
    pub fn process(&self) -> Response {
        // Safe to use body without re-checking signature
        Response::from_body(&self.body)
    }
}
```

When to use: few states (2-4), linear transitions. When not to use: many states, complex branching -- use runtime enums instead.

## Enum State Machine

The compiler forces handling every variant through exhaustive `match`. Adding a new variant produces compile errors at every unhandled site.

```rust
pub enum ConnectionState {
    Connecting { addr: SocketAddr, attempt: u32 },
    Connected { stream: TcpStream, established_at: Instant },
    Draining { pending: Vec<Bytes>, deadline: Instant },
    Closed { reason: CloseReason },
}

pub enum CloseReason {
    Graceful,
    Timeout,
    Error(String),
}

impl ConnectionState {
    pub fn transition(self, event: Event) -> Self {
        match (self, event) {
            (Self::Connecting { addr, attempt }, Event::Success(stream)) => {
                Self::Connected { stream, established_at: Instant::now() }
            }
            (Self::Connecting { addr, attempt }, Event::Failure) if attempt < 3 => {
                Self::Connecting { addr, attempt: attempt + 1 }
            }
            (Self::Connecting { .. }, Event::Failure) => {
                Self::Closed { reason: CloseReason::Timeout }
            }
            (Self::Connected { stream, .. }, Event::Shutdown) => {
                Self::Draining { pending: vec![], deadline: Instant::now() + DRAIN_TIMEOUT }
            }
            // Every state + event combination must be handled
            (state, _) => state,
        }
    }
}
```

Anti-pattern this replaces: `struct Connection { state: String, stream: Option<TcpStream>, ... }` where invalid combinations compile fine.

## Cow for Conditional Allocation

Avoid allocation when the input already satisfies the output requirement.

```rust
use std::borrow::Cow;

/// Normalize a path, only allocating if modification is needed.
fn normalize_path(path: &str) -> Cow<'_, str> {
    if path.contains("//") {
        Cow::Owned(path.replace("//", "/"))
    } else {
        Cow::Borrowed(path)
    }
}

/// Use in hot paths like header processing where most values pass through unchanged.
fn normalize_header_value(value: &str) -> Cow<'_, str> {
    let trimmed = value.trim();
    if trimmed.len() == value.len() {
        Cow::Borrowed(value)
    } else {
        Cow::Owned(trimmed.to_owned())
    }
}
```

## Extension Traits

Add methods to foreign types without wrapping them. Convention: `{Type}Ext`, visibility `pub(crate)`.

```rust
pub(crate) trait HeaderMapExt {
    fn get_str(&self, name: &str) -> Option<&str>;
    fn has_sse_content_type(&self) -> bool;
    fn is_streaming_request(&self) -> bool;
}

impl HeaderMapExt for axum::http::HeaderMap {
    fn get_str(&self, name: &str) -> Option<&str> {
        self.get(name)?.to_str().ok()
    }

    fn has_sse_content_type(&self) -> bool {
        self.get_str("content-type")
            .map_or(false, |ct| ct.starts_with("text/event-stream"))
    }

    fn is_streaming_request(&self) -> bool {
        self.get_str("accept")
            .map_or(false, |a| a.contains("text/event-stream"))
    }
}
```

## Sealed Traits

Prevent external crates from implementing your trait. This allows adding methods in future versions without a breaking change.

```rust
// Private module -- external crates cannot access `Sealed`
mod private {
    pub trait Sealed {}
}

/// Public trait with private supertrait.
/// External crates can use it but cannot implement it.
pub trait EventHandler: private::Sealed {
    fn handle(&self, event: &Event) -> Result<(), HandleError>;
    // Future: can add methods with default impls without breaking downstream
}

// Only your crate's types can implement both traits
impl private::Sealed for StreamHandler {}
impl EventHandler for StreamHandler {
    fn handle(&self, event: &Event) -> Result<(), HandleError> {
        // ...
        Ok(())
    }
}
```

## Newtype Pattern

Wrap primitives to create distinct types that cannot be accidentally swapped. Keep the inner field private.

```rust
/// Request identifier -- distinct from any other u64 in the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RequestId(u64);

impl RequestId {
    pub fn new(id: u64) -> Self { Self(id) }
    pub fn as_u64(&self) -> u64 { self.0 }
}

/// User identifier -- same underlying type, but the compiler prevents mixing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UserId(u64);

// This won't compile:
// fn lookup(req: RequestId) { ... }
// lookup(user_id)  // ERROR: expected RequestId, found UserId
```

Derive `Display`, `From`, `Serialize`/`Deserialize` as needed. Keep the inner field private so you can change the representation later.
