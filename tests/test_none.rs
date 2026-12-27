use lockfree_object_pool::NoneObjectPool;

#[test]
fn test_none_01() {
    let pool = NoneObjectPool::<u32>::new(Default::default);
    for _ in 0..2 {
        let mut _v = pool.pull();
        assert!(*_v == 0);
        *_v += 1;
    }
}

#[test]
fn test_none_02() {
    use std::sync::Arc;
    let pool = Arc::new(NoneObjectPool::<u32>::new(Default::default));
    for _ in 0..2 {
        let mut _v = pool.pull_owned();
        assert!(*_v == 0);
        *_v += 1;
    }
}
