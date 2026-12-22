//! Whether something that is shared is still the one that something else was made from.
//!
//! Where it is in memory does not tell that alone: once it is gone, what comes next can be put at the
//! very same place, and would be taken for it.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Weak};

/// Tells which one something shared is. It does not keep that, but the place where it was: nothing
/// else is there for as long as this remembers it.
pub struct Same<T>(Weak<T>);

impl<T> Same<T> {
    pub fn of(it: &Arc<T>) -> Same<T> {
        Same(Arc::downgrade(it))
    }
}

impl<T> Clone for Same<T> {
    fn clone(&self) -> Same<T> {
        Same(self.0.clone())
    }
}

impl<T> PartialEq for Same<T> {
    fn eq(&self, other: &Same<T>) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl<T> Eq for Same<T> {}

impl<T> Hash for Same<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.as_ptr().hash(state);
    }
}

impl<T> fmt::Debug for Same<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:p}", self.0.as_ptr())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_after_something_is_not_taken_for_it() {
        let first = Arc::new([1.0f64; 8]);
        let is = Same::of(&first);
        assert_eq!(is, Same::of(&first.clone()));
        assert_ne!(is, Same::of(&Arc::new([1.0; 8])), "as large, with the same in it");
        // It is gone, though it is remembered, and none of those that come next is at its place.
        let gone = Arc::downgrade(&first);
        drop(first);
        assert!(gone.upgrade().is_none());
        drop(gone);
        let next: Vec<_> = (0..1000).map(|_| Arc::new([2.0f64; 8])).collect();
        assert!(next.iter().all(|next| Same::of(next) != is));
    }
}
