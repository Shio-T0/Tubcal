//! Properties and callbacks. A property knows whether it changed since Kotlin was
//! last told, so only what's new crosses over.

use crate::{Model, ModelRc, SharedString};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

thread_local! {
    static TURN: Cell<u64> = const { Cell::new(1) };
}

/// The number of this change: each is one more than the last.
pub(crate) fn turn() -> u64 {
    TURN.with(|t| {
        t.set(t.get() + 1);
        t.get()
    })
}

/// What Kotlin can be shown.
pub trait Shown {
    fn json(&self) -> Value;
    /// When something inside it changed last: a list is changed in place.
    fn at(&self) -> u64 {
        0
    }
}
/// What Kotlin can give.
pub trait Given: Sized {
    fn read(v: &Value) -> Option<Self>;
}

/// The desktop's pictures stay there: Kotlin has its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Image;

impl Shown for Image {
    fn json(&self) -> Value {
        Value::Null
    }
}
impl Shown for SharedString {
    fn json(&self) -> Value {
        Value::from(self.as_str())
    }
}
impl Given for SharedString {
    fn read(v: &Value) -> Option<Self> {
        v.as_str().map(Into::into)
    }
}
impl Shown for bool {
    fn json(&self) -> Value {
        json!(self)
    }
}
impl Given for bool {
    fn read(v: &Value) -> Option<Self> {
        v.as_bool()
    }
}
impl Shown for i32 {
    fn json(&self) -> Value {
        json!(self)
    }
}
impl Given for i32 {
    fn read(v: &Value) -> Option<Self> {
        v.as_i64().and_then(|n| n.try_into().ok())
    }
}
impl Shown for f32 {
    fn json(&self) -> Value {
        json!(self)
    }
}
impl Given for f32 {
    fn read(v: &Value) -> Option<Self> {
        v.as_f64().map(|n| n as f32)
    }
}
impl<T: Shown + Clone> Shown for ModelRc<T> {
    fn json(&self) -> Value {
        Value::Array(self.iter().map(|x| x.json()).collect())
    }
    fn at(&self) -> u64 {
        self.0.as_ref().map_or(0, |m| m.at.get())
    }
}

pub struct Prop<T> {
    value: RefCell<T>,
    set: Cell<u64>,
    told: Cell<u64>,
}

impl<T: Default> Default for Prop<T> {
    fn default() -> Self {
        Prop::new(T::default())
    }
}

impl<T> Prop<T> {
    pub fn new(value: T) -> Self {
        Prop { value: RefCell::new(value), set: Cell::new(0), told: Cell::new(0) }
    }
}

impl<T: Clone + PartialEq> Prop<T> {
    pub fn get(&self) -> T {
        self.value.borrow().clone()
    }
    pub fn set(&self, v: T) {
        if *self.value.borrow() != v {
            *self.value.borrow_mut() = v;
            self.set.set(turn());
        }
    }
}

impl<T: Shown> Prop<T> {
    /// What it holds, if it's new to Kotlin, or anyway.
    pub fn news(&self, anyway: bool) -> Option<Value> {
        let v = self.value.borrow();
        let at = self.set.get().max(v.at());
        if !anyway && at <= self.told.get() {
            return None;
        }
        self.told.set(at);
        Some(v.json())
    }
}

/// A callback: what it does is said once, by the room.
pub struct Call<F: ?Sized>(RefCell<Option<Rc<F>>>);

impl<F: ?Sized> Default for Call<F> {
    fn default() -> Self {
        Call(RefCell::new(None))
    }
}
impl<F: ?Sized> Call<F> {
    pub fn on(&self, f: Rc<F>) {
        *self.0.borrow_mut() = Some(f);
    }
    /// Taken out first: what it does may ask for it again.
    pub fn get(&self) -> Option<Rc<F>> {
        self.0.borrow().clone()
    }
}

pub trait Global<'a> {
    fn here() -> Self;
}

pub trait ComponentHandle {
    fn global<'a, T: Global<'a>>(&'a self) -> T {
        T::here()
    }
}
