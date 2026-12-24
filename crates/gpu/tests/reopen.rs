//! The card opens again after its device is gone, though the list of cards is kept.

#[test]
fn opens_again_after_a_lost_device() {
    let _guard = gpu::test_lock();
    let first = match gpu::Gpu::open(None) {
        Ok(gpu) => gpu,
        Err(e) if e.contains("no graphics card") => {
            eprintln!("skipped: {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    first.device.destroy();
    let second = gpu::Gpu::open(None).unwrap();
    assert_eq!(
        gpu::smoke_on(&second, 64, 64).unwrap(),
        gpu::smoke_cpu(64, 64)
    );
}
