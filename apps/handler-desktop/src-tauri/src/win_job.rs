//! Windows Job Object guard ensuring zero orphan child processes (`OpenConsole.exe`,
//! `powershell.exe`, `wsl.exe`, MCP stdio servers, tool subprocesses) survive when
//! Handler exits or terminates unexpectedly.

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const JOB_OBJECT_LIMIT_BREAKAWAY_OK: u32 = 0x0000_0800;

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    extern "system" {
        fn CreateJobObjectW(lp_job_attributes: *mut c_void, lp_name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            h_job: *mut c_void,
            job_object_information_class: u32,
            lp_job_object_information: *const c_void,
            cb_job_object_information_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(h_job: *mut c_void, h_process: *mut c_void) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    struct JobHandle(usize);

    static PROCESS_JOB: OnceLock<Option<JobHandle>> = OnceLock::new();

    /// Attaches the current Handler process to an anonymous Win32 Job Object configured with
    /// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. Keeping the handle open for the process lifetime
    /// guarantees the Windows kernel terminates all child processes the instant Handler exits.
    pub fn attach_kill_on_close_job() {
        let _ = PROCESS_JOB.get_or_init(|| unsafe {
            let h_job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if h_job.is_null() {
                return None;
            }
            let mut info = JobObjectExtendedLimitInformation::default();
            info.basic_limit_information.limit_flags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            let ok = SetInformationJobObject(
                h_job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                &info as *const _ as *const c_void,
                std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
            );
            if ok == 0 {
                let _ = CloseHandle(h_job);
                return None;
            }
            let assigned = AssignProcessToJobObject(h_job, GetCurrentProcess());
            if assigned == 0 {
                // Process may already belong to a nested-disallowed job on older Windows; fail soft.
                let _ = CloseHandle(h_job);
                return None;
            }
            Some(JobHandle(h_job as usize))
        });
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn attach_kill_on_close_job() {}
}

pub use imp::attach_kill_on_close_job;
