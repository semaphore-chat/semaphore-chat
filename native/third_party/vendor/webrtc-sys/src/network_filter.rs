// Semaphore patch: the interface name rule of `src/network_filter.cpp`, which
// the peer connection factory applies on Linux, for tests.

#[cxx::bridge(namespace = "livekit_ffi")]
pub mod ffi {
    unsafe extern "C++" {
        include!("livekit/network_filter.h");

        fn keep_interfaces(names: &Vec<String>) -> Vec<bool>;
    }
}
