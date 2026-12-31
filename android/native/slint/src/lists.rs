//! Lists that are changed row by row.

use crate::props::turn;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub trait Model {
    type Data;
    fn row_count(&self) -> usize;
    fn row_data(&self, row: usize) -> Option<Self::Data>;
    fn set_row_data(&self, _row: usize, _data: Self::Data) {}
    fn iter(&self) -> std::vec::IntoIter<Self::Data> {
        (0..self.row_count()).filter_map(|i| self.row_data(i)).collect::<Vec<_>>().into_iter()
    }
}

pub struct VecModel<T> {
    rows: RefCell<Vec<T>>,
    /// When it was last changed.
    pub(crate) at: Cell<u64>,
}

impl<T> Default for VecModel<T> {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl<T> From<Vec<T>> for VecModel<T> {
    fn from(v: Vec<T>) -> Self {
        VecModel { rows: RefCell::new(v), at: Cell::new(turn()) }
    }
}

impl<T> VecModel<T> {
    fn change<R>(&self, f: impl FnOnce(&mut Vec<T>) -> R) -> R {
        self.at.set(turn());
        f(&mut self.rows.borrow_mut())
    }
    pub fn set_vec(&self, v: impl Into<Vec<T>>) {
        self.change(|r| *r = v.into());
    }
    pub fn push(&self, x: T) {
        self.change(|r| r.push(x));
    }
    pub fn remove(&self, i: usize) -> T {
        self.change(|r| r.remove(i))
    }
}

impl<T: Clone> Model for VecModel<T> {
    type Data = T;
    fn row_count(&self) -> usize {
        self.rows.borrow().len()
    }
    fn row_data(&self, row: usize) -> Option<T> {
        self.rows.borrow().get(row).cloned()
    }
    fn set_row_data(&self, row: usize, data: T) {
        self.change(|r| {
            if let Some(x) = r.get_mut(row) {
                *x = data;
            }
        });
    }
}

/// A list somebody else may hold too. Two are the same when they're one list.
pub struct ModelRc<T>(pub(crate) Option<Rc<VecModel<T>>>);

impl<T> ModelRc<T> {
    pub fn new(m: VecModel<T>) -> Self {
        ModelRc(Some(Rc::new(m)))
    }
}
impl<T: 'static> ModelRc<T> {
    /// The list itself, to change it in place.
    pub fn as_any(&self) -> &dyn std::any::Any {
        match &self.0 {
            Some(m) => &**m,
            None => &(),
        }
    }
}
impl<T> Default for ModelRc<T> {
    fn default() -> Self {
        ModelRc(None)
    }
}
impl<T> Clone for ModelRc<T> {
    fn clone(&self) -> Self {
        ModelRc(self.0.clone())
    }
}
impl<T> PartialEq for ModelRc<T> {
    fn eq(&self, o: &Self) -> bool {
        match (&self.0, &o.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}
impl<T> From<Rc<VecModel<T>>> for ModelRc<T> {
    fn from(m: Rc<VecModel<T>>) -> Self {
        ModelRc(Some(m))
    }
}
impl<T: Clone> Model for ModelRc<T> {
    type Data = T;
    fn row_count(&self) -> usize {
        self.0.as_ref().map_or(0, |m| m.row_count())
    }
    fn row_data(&self, row: usize) -> Option<T> {
        self.0.as_ref().and_then(|m| m.row_data(row))
    }
    fn set_row_data(&self, row: usize, data: T) {
        if let Some(m) = &self.0 {
            m.set_row_data(row, data);
        }
    }
}
