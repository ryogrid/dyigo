//! Small integers in interface values. Oracle: staticuint64s in runtime/iface.go.

/// So that they need no memory.
#[no_mangle]
pub static rt_small_ints: [u64; 256] = {
    let mut a = [0; 256];
    let mut i = 0;
    while i < 256 {
        a[i] = i as u64;
        i += 1;
    }
    a
};
