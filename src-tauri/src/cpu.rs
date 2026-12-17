use anyhow::{Result, ensure};
use std::{
    mem::{offset_of, size_of},
    os::windows::io::AsRawHandle,
    process::Child,
};
use windows::Win32::{
    Foundation::HANDLE,
    System::{
        SystemInformation::{
            GetLogicalProcessorInformationEx, PROCESSOR_RELATIONSHIP, RelationProcessorCore,
            SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX as Entry,
        },
        Threading::{
            GetActiveProcessorGroupCount, GetCurrentProcess, GetProcessAffinityMask,
            SetProcessAffinityMask,
        },
    },
};

fn select(cores: &[(u8, usize)], allowed: usize) -> Option<usize> {
    let highest = cores.iter().map(|c| c.0).max()?;
    let mut mask = 0;
    let mut all = 0;
    for &(class, bits) in cores {
        if bits == 0 || all & bits != 0 {
            return None;
        }
        all |= bits;
        if class == highest {
            mask |= bits;
        }
    }
    let available = mask & allowed;
    (available != 0 && available != allowed && allowed & !all == 0).then_some(available)
}

fn affinity(process: HANDLE) -> Option<usize> {
    let (mut accessible, mut system) = (0, 0);
    // The handle is borrowed from the current process or a live Child.
    unsafe {
        GetProcessAffinityMask(process, &mut accessible, &mut system).ok()?;
    }
    Some(accessible & system)
}

pub fn performance_mask() -> Option<usize> {
    // A Windows affinity mask addresses a single processor group. Leave
    // multi-group and homogeneous machines entirely under OS scheduling.
    unsafe {
        if GetActiveProcessorGroupCount() != 1 {
            return None;
        }
        let allowed = affinity(GetCurrentProcess())?;
        let mut bytes = 0;
        let _ = GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut bytes);
        let mut buf = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
        if buf.is_empty() {
            return None;
        }
        let base = buf.as_mut_ptr().cast::<u8>();
        GetLogicalProcessorInformationEx(RelationProcessorCore, Some(base.cast()), &mut bytes)
            .ok()?;
        // Entries are variable-sized. Bounds-check the fixed header and the
        // first PROCESSOR_RELATIONSHIP before reading either, not the full union.
        let mut off = 0;
        let mut cores = vec![];
        let head = offset_of!(Entry, Anonymous);
        while off < bytes as usize {
            if bytes as usize - off < head {
                return None;
            }
            let entry = base.add(off).cast::<Entry>();
            let len = std::ptr::addr_of!((*entry).Size).read_unaligned() as usize;
            if len < head + size_of::<PROCESSOR_RELATIONSHIP>()
                || len > bytes as usize - off
                || std::ptr::addr_of!((*entry).Relationship).read_unaligned()
                    != RelationProcessorCore
            {
                return None;
            }
            let core = base
                .add(off + head)
                .cast::<PROCESSOR_RELATIONSHIP>()
                .read_unaligned();
            if core.GroupCount != 1 || core.GroupMask[0].Group != 0 {
                return None;
            }
            cores.push((core.EfficiencyClass, core.GroupMask[0].Mask));
            off += len;
        }
        select(&cores, allowed)
    }
}

pub fn bind(child: &mut Child, mask: Option<usize>) -> Result<()> {
    let Some(mask) = mask else { return Ok(()) };
    let handle = HANDLE(child.as_raw_handle());
    let ok = affinity(handle).is_some_and(|old| mask != 0 && old & mask == mask)
        && unsafe { SetProcessAffinityMask(handle, mask).is_ok() }
        && affinity(handle) == Some(mask);
    if !ok {
        let _ = child.kill();
        let _ = child.wait();
    }
    ensure!(ok, "无法使用性能核，请在模型设置关闭“仅使用性能核”后重试");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hybrid_with_smt_and_restricted_masks() {
        let cores = [(0, 1), (2, 6), (0, 8), (2, 48)];
        assert_eq!(select(&cores, 63), Some(54));
        assert_eq!(select(&cores, 19), Some(18));
        assert_eq!(select(&cores, 9), None);
        assert_eq!(select(&cores, 54), None);
        assert_eq!(select(&[(0, 3), (0, 12)], 15), None);
        assert_eq!(select(&[(1, 3), (2, 2)], 3), None);
    }
    #[test]
    fn native_topology_and_child_affinity() -> Result<()> {
        use std::{
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };
        let parent = affinity(unsafe { GetCurrentProcess() }).unwrap();
        let fast = performance_mask();
        println!("Windows allowed mask {parent:x}, hybrid {fast:x?}");
        let mut child = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "cpu::tests::hybrid_with_smt_and_restricted_masks",
            ])
            .creation_flags(0x08000000)
            .stdout(Stdio::null())
            .spawn()?;
        bind(
            &mut child,
            Some(fast.unwrap_or(parent & parent.wrapping_neg())),
        )?;
        assert!(child.wait()?.success());
        assert_eq!(affinity(unsafe { GetCurrentProcess() }), Some(parent));
        Ok(())
    }
}
