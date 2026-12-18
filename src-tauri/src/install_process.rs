//! A child process owned by the installer. Windows jobs keep cancellation and
//! app shutdown from leaving uv's build/download subprocesses behind.
use std::{io, process::Child};

pub struct InstallProcess {
    pub child: Child,
    #[cfg(windows)]
    job: usize,
}

impl InstallProcess {
    pub fn new(mut child: Child) -> io::Result<Self> {
        #[cfg(windows)]
        unsafe {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::{
                Foundation::CloseHandle,
                System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE},
            };
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() { let error = io::Error::last_os_error(); let _ = child.kill(); let _ = child.wait(); return Err(error); }
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let configured = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits as *const _ as *const _, std::mem::size_of_val(&limits) as u32) != 0;
            let assigned = configured && AssignProcessToJobObject(job, child.as_raw_handle()) != 0;
            if !assigned {
                let error = io::Error::last_os_error(); CloseHandle(job); let _ = child.kill(); let _ = child.wait(); return Err(error);
            }
            Ok(Self { child, job: job as usize })
        }
        #[cfg(not(windows))]
        { Ok(Self { child }) }
    }
    pub fn terminate(&mut self) {
        #[cfg(windows)]
        unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(self.job as _, 1); }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Drop for InstallProcess {
    fn drop(&mut self) {
        self.terminate();
        #[cfg(windows)]
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.job as _); }
    }
}
