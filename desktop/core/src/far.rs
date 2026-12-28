//! The Assistant, asked from a phone that's linked to this computer. The Phone
//! module has the line and knows nothing of the Assistant; the Assistant answers
//! and knows nothing of the line. They meet here, on the interface thread.

use serde_json::Value;
use std::sync::Arc;

/// Something on the line.
pub enum Sent {
    Words(Value),
    /// Sound: 16 bit, one channel.
    Bytes(Vec<u8>),
    /// The line is gone: the phone hung up, or it broke.
    End,
}

/// The way to the phone, from any thread.
#[derive(Clone)]
pub struct Out(Arc<dyn Fn(Sent) + Send + Sync>);

impl Out {
    pub fn new(f: impl Fn(Sent) + Send + Sync + 'static) -> Out {
        Out(Arc::new(f))
    }
    pub fn say(&self, v: Value) {
        (self.0)(Sent::Words(v));
    }
    pub fn bytes(&self, b: Vec<u8>) {
        (self.0)(Sent::Bytes(b));
    }
    /// That was all.
    pub fn end(&self) {
        (self.0)(Sent::End);
    }
}

pub trait Answers {
    /// Whether it's set up, and what it can do: `{ready, trouble, mind, hears, speaks}`.
    fn state(&self) -> Value;
    /// A line begins with a question or a wish. What comes after is given to the
    /// function this returns.
    fn line(&self, ask: Value, out: Out) -> Box<dyn FnMut(Sent)>;
}
