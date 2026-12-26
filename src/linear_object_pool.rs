use crate::page::{Page, PageId};
use crate::{
    linear_owned_reusable::LinearOwnedReusable, linear_page::LinearPage,
    linear_reusable::LinearReusable,
};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicPtr, Ordering};

/// ObjectPool use a lockfree vector to secure multithread access to pull.
///
/// The lockfree vector is implemented as linked list.
///
/// # Example
/// ```rust
///  use lockfree_object_pool::LinearObjectPool;
///
///  let pool = LinearObjectPool::<u32>::new(
///    ||  Default::default(),
///    |v| {
///      *v = 0;
///    }
///  );
///  let mut item = pool.pull();
///
///  *item = 5;
///  let work = *item * 5;
/// ```
pub struct LinearObjectPool<T> {
    reset: Box<dyn Fn(&mut T) + Send + Sync>,
    init: Box<dyn Fn() -> T + Send + Sync>,
    head: LinearPage<T>,
    // Last page (never the head) where an allocation succeeded; null means start at head.
    // Pages are boxed and never removed, so the pointer stays valid for the pool's lifetime.
    hint: AtomicPtr<LinearPage<T>>,
}

impl<T> LinearObjectPool<T> {
    ///
    /// Create an new [`LinearObjectPool`]
    ///
    /// # Arguments
    /// * `init`  closure to create new item
    /// * `reset` closure to reset item before reusage
    ///
    /// # Example
    /// ```rust
    ///  use lockfree_object_pool::LinearObjectPool;
    ///
    ///  let pool = LinearObjectPool::<u32>::new(
    ///    ||  Default::default(),
    ///    |v| {
    ///      *v = 0;
    ///    }
    ///  );
    /// ```
    #[inline]
    pub fn new<R, I>(init: I, reset: R) -> Self
    where
        R: Fn(&mut T) + 'static + Send + Sync,
        I: Fn() -> T + 'static + Clone + Send + Sync,
    {
        Self {
            reset: Box::new(reset),
            init: Box::new(init.clone()),
            head: LinearPage::new(init),
            hint: AtomicPtr::new(ptr::null_mut()),
        }
    }

    ///
    /// Create a new element. When the element is dropped, it returns in the pull.
    ///
    /// # Example
    /// ```rust
    ///  use lockfree_object_pool::LinearObjectPool;
    ///
    ///  let pool = LinearObjectPool::<u32>::new(
    ///    ||  Default::default(),
    ///    |v| {
    ///      *v = 0;
    ///    }
    ///  );
    ///  let mut item = pool.pull();
    /// ```
    #[inline]
    pub fn pull(&self) -> LinearReusable<'_, T> {
        let (page, page_id) = self.alloc_page();
        unsafe { LinearReusable::new(self, page_id, page) }
    }

    ///
    /// Create a new element. When the element is dropped, it returns in the pull.
    ///
    /// # Example
    /// ```rust
    ///  use lockfree_object_pool::LinearObjectPool;
    ///  use std::sync::Arc;
    ///
    ///  let pool = Arc::new(LinearObjectPool::<u32>::new(
    ///    ||  Default::default(),
    ///    |v| {
    ///      *v = 0;
    ///    }
    ///  ));
    ///  let mut item = pool.pull_owned();
    /// ```
    #[inline]
    pub fn pull_owned(self: &Arc<Self>) -> LinearOwnedReusable<T> {
        let (page, page_id) = self.alloc_page();
        unsafe { LinearOwnedReusable::new(self.clone(), page_id, page) }
    }

    #[inline]
    fn alloc_page(&self) -> (&Page<T>, PageId) {
        // Fast path: the page that last had a free slot.
        let hint = self.hint.load(Ordering::Relaxed);
        if !hint.is_null() {
            // SAFETY: hint was set from a boxed page that lives as long as the pool.
            let page = unsafe { &*hint };
            if let Some(id) = page.page.alloc() {
                return (&page.page, id);
            }
        }
        // Slow path: walk from head so slots freed in earlier pages are reused.
        let (found, id) = self.head.alloc(&self.init);
        if ptr::eq(found, &self.head) {
            self.hint.store(ptr::null_mut(), Ordering::Relaxed);
        } else {
            self.hint.store(
                found as *const LinearPage<T> as *mut LinearPage<T>,
                Ordering::Relaxed,
            );
        }
        (&found.page, id)
    }

    #[inline]
    pub(crate) fn get_reset_callback(&self) -> &dyn Fn(&mut T) {
        &self.reset
    }
}

#[cfg(test)]
mod tests {
    use super::LinearObjectPool;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn freed_slot_in_earlier_page_is_reused() {
        let created = Arc::new(AtomicUsize::new(0));
        let c = created.clone();
        let pool = LinearObjectPool::<u64>::new(
            move || {
                c.fetch_add(1, Ordering::SeqCst);
                0
            },
            |_| {},
        );
        // Fill two full pages (2 * 32 slots).
        let mut held: Vec<_> = (0..64).map(|_| pool.pull()).collect();
        assert_eq!(created.load(Ordering::SeqCst), 64);
        // Free one slot from the first page, then keep the last page full.
        held.remove(0);
        // The hint points at the second page, which is full, so the pull must
        // fall back to the walk and reuse the freed slot instead of allocating.
        let _again = pool.pull();
        assert_eq!(created.load(Ordering::SeqCst), 64);
    }

    #[test]
    fn hint_serves_repeated_pulls_without_growth() {
        let created = Arc::new(AtomicUsize::new(0));
        let c = created.clone();
        let pool = LinearObjectPool::<u64>::new(
            move || {
                c.fetch_add(1, Ordering::SeqCst);
                0
            },
            |_| {},
        );
        let held: Vec<_> = (0..96).map(|_| pool.pull()).collect();
        assert_eq!(created.load(Ordering::SeqCst), 96);
        drop(held);
        for _ in 0..1000 {
            let _x = pool.pull();
        }
        assert_eq!(created.load(Ordering::SeqCst), 96);
    }
}
