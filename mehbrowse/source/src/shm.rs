//! Memory shared with the screen, so pictures don't have to be sent through a pipe.
use x11rb::connection::Connection;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

pub struct Shm {
    pub ptr: *mut u8,
    pub seg: u32,
}
impl Shm {
    pub fn new(c: &RustConnection, len: usize) -> Result<Shm, String> {
        let bad = "Shared memory with the screen isn't available".to_string();
        unsafe {
            let id = libc::shmget(libc::IPC_PRIVATE, len, libc::IPC_CREAT | 0o600);
            if id < 0 {
                return Err(bad);
            }
            let ptr = libc::shmat(id, std::ptr::null(), 0);
            let seg = c.generate_id().map_err(|e| e.to_string())?;
            let ok = c.shm_attach(seg, id as u32, false).ok().is_some_and(|k| k.check().is_ok());
            libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut()); // gone once we both let go
            if !ok || ptr as isize == -1 {
                return Err(bad);
            }
            Ok(Shm { ptr: ptr as *mut u8, seg })
        }
    }
    pub fn free(self, c: &RustConnection) {
        let _ = c.shm_detach(self.seg);
        unsafe { libc::shmdt(self.ptr as *const _) };
    }
}
