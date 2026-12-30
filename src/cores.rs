//! How many threads the CPU backend runs: one for each core of the
//! processor's fastest kind, as the operating system describes them.

/// The processor's physical cores, as the operating system describes them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cores {
    /// One entry per physical core: how fast its kind is beside the others.
    /// Higher is faster; all equal on a processor of one kind. Empty when the
    /// operating system does not say.
    pub classes: Vec<u32>,
    /// The logical processors this process may run on.
    pub usable: usize,
}

/// How many threads the model computes with on the CPU.
pub fn threads(cores: &Cores) -> usize {
    let fastest = cores.classes.iter().max().map_or(0, |top| {
        cores.classes.iter().filter(|class| *class == top).count()
    });
    let chosen = if fastest > 0 {
        fastest
    } else if cores.usable <= 4 {
        cores.usable
    } else {
        cores.usable / 2
    };
    chosen.clamp(1, cores.usable.max(1))
}

/// The cores of this machine.
pub fn detect() -> Cores {
    Cores {
        classes: from_system(),
        usable: std::thread::available_parallelism().map_or(0, std::num::NonZero::get),
    }
}

#[cfg(target_os = "macos")]
fn from_system() -> Vec<u32> {
    use std::ffi::{CString, c_void};

    fn sysctl(name: &str) -> Option<u32> {
        let name = CString::new(name).ok()?;
        let mut value: i32 = 0;
        let mut len = size_of::<i32>();
        let code = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                (&raw mut value).cast::<c_void>(),
                &raw mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        (code == 0).then(|| u32::try_from(value).ok()).flatten()
    }

    // The levels run from the fastest, `hw.perflevel0`, down.
    let levels = sysctl("hw.nperflevels").unwrap_or(0);
    let mut classes = Vec::new();
    for level in 0..levels {
        let cores = sysctl(&format!("hw.perflevel{level}.physicalcpu")).unwrap_or(0);
        classes.extend(std::iter::repeat_n(levels - 1 - level, cores as usize));
    }
    if classes.is_empty() {
        classes = vec![0; sysctl("hw.physicalcpu").unwrap_or(0) as usize];
    }
    classes
}

#[cfg(target_os = "linux")]
fn from_system() -> Vec<u32> {
    sysfs::classes(&|path| std::fs::read_to_string(path).ok())
}

/// The processor as the kernel describes it under `/sys/devices`.
#[cfg(any(target_os = "linux", test))]
mod sysfs {
    use std::collections::BTreeMap;

    const CPUS: &str = "/sys/devices/system/cpu";

    /// One entry per physical core among the online processors, its kind
    /// taken from `cpu_capacity` where the kernel rates the cores (Arm), or
    /// else from membership of the `cpu_core` device (Intel's hybrid
    /// processors); without either, every core is of one kind.
    pub fn classes(read: &dyn Fn(&str) -> Option<String>) -> Vec<u32> {
        let performance = read("/sys/devices/cpu_core/cpus").map(|text| list(&text));
        let mut cores = BTreeMap::new();
        for cpu in list(&read(&format!("{CPUS}/online")).unwrap_or_default()) {
            let siblings = read(&format!("{CPUS}/cpu{cpu}/topology/core_cpus_list"))
                .or_else(|| read(&format!("{CPUS}/cpu{cpu}/topology/thread_siblings_list")));
            let Some(core) = siblings.and_then(|text| list(&text).into_iter().min()) else {
                return Vec::new();
            };
            let class = read(&format!("{CPUS}/cpu{cpu}/cpu_capacity"))
                .and_then(|text| text.trim().parse().ok())
                .or_else(|| {
                    performance
                        .as_ref()
                        .map(|cpus| u32::from(cpus.contains(&cpu)))
                })
                .unwrap_or(0);
            cores.insert(core, class);
        }
        cores.into_values().collect()
    }

    /// The processors a list such as `0-3,8,10-11` names.
    pub fn list(text: &str) -> Vec<usize> {
        text.split(',')
            .map(str::trim)
            .filter(|range| !range.is_empty())
            .flat_map(|range| {
                let (first, last) = range.split_once('-').unwrap_or((range, range));
                let first = first.parse().unwrap_or(0);
                first..=last.parse().unwrap_or(first)
            })
            .collect()
    }
}

#[cfg(windows)]
fn from_system() -> Vec<u32> {
    use windows_sys::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore,
    };

    let mut size = 0u32;
    unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &raw mut size)
    };
    if size == 0 {
        return Vec::new();
    }
    let mut buffer = vec![0u64; (size as usize).div_ceil(size_of::<u64>())];
    let ok = unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            buffer.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    if ok == 0 {
        return Vec::new();
    }
    let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), size as usize) };
    windows::classes(bytes)
}

/// The records `GetLogicalProcessorInformationEx` writes, one after another,
/// each as long as its `Size` says: a core's record carries one group mask and
/// is shorter than the Rust type, whose union holds the longest kind.
#[cfg(windows)]
mod windows {
    use std::mem::offset_of;
    use windows_sys::Win32::System::SystemInformation::{
        LOGICAL_PROCESSOR_RELATIONSHIP, PROCESSOR_RELATIONSHIP, RelationProcessorCore,
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };

    const RELATIONSHIP: usize = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Relationship);
    const SIZE: usize = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Size);
    const CLASS: usize = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous)
        + offset_of!(PROCESSOR_RELATIONSHIP, EfficiencyClass);
    const HEADER: usize = SIZE + size_of::<u32>();

    /// The efficiency class of each core record in `bytes`.
    pub fn classes(bytes: &[u8]) -> Vec<u32> {
        let mut classes = Vec::new();
        let mut offset = 0;
        while let Some(header) = bytes.get(offset..offset + HEADER) {
            let relationship = LOGICAL_PROCESSOR_RELATIONSHIP::from_le_bytes(
                header[RELATIONSHIP..RELATIONSHIP + size_of::<LOGICAL_PROCESSOR_RELATIONSHIP>()]
                    .try_into()
                    .expect("the header holds the relationship"),
            );
            let size = u32::from_le_bytes(
                header[SIZE..SIZE + size_of::<u32>()]
                    .try_into()
                    .expect("the header holds the size"),
            ) as usize;
            let Some(record) = bytes.get(offset..offset + size.max(HEADER)) else {
                break;
            };
            if relationship == RelationProcessorCore {
                if let Some(class) = record.get(CLASS) {
                    classes.push(u32::from(*class));
                }
            }
            offset += size.max(HEADER);
        }
        classes
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::System::SystemInformation::{GROUP_AFFINITY, RelationNumaNode};

        /// A record as the system writes it: the header, then the processor
        /// relationship with its one group mask, and nothing of the union's
        /// longer kinds.
        fn record(relationship: LOGICAL_PROCESSOR_RELATIONSHIP, class: u8) -> Vec<u8> {
            let size = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous)
                + offset_of!(PROCESSOR_RELATIONSHIP, GroupMask)
                + size_of::<GROUP_AFFINITY>();
            let mut bytes = vec![0u8; size];
            bytes[RELATIONSHIP..RELATIONSHIP + 4].copy_from_slice(&relationship.to_le_bytes());
            bytes[SIZE..SIZE + 4].copy_from_slice(&(size as u32).to_le_bytes());
            bytes[CLASS] = class;
            bytes
        }

        #[test]
        fn every_core_record_counts_including_the_last() {
            let mut bytes = record(RelationProcessorCore, 1);
            bytes.extend(record(RelationProcessorCore, 1));
            bytes.extend(record(RelationProcessorCore, 0));
            bytes.extend(record(RelationProcessorCore, 0));
            assert_eq!(classes(&bytes), vec![1, 1, 0, 0]);
        }

        #[test]
        fn records_of_other_kinds_are_passed_over() {
            let mut bytes = record(RelationNumaNode, 7);
            bytes.extend(record(RelationProcessorCore, 1));
            assert_eq!(classes(&bytes), vec![1]);
        }

        #[test]
        fn a_record_cut_short_ends_the_walk() {
            let mut bytes = record(RelationProcessorCore, 1);
            bytes.extend(&record(RelationProcessorCore, 1)[..HEADER + 1]);
            assert_eq!(classes(&bytes), vec![1]);
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn from_system() -> Vec<u32> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cores(classes: &[u32], usable: usize) -> Cores {
        Cores {
            classes: classes.to_vec(),
            usable,
        }
    }

    #[test]
    fn one_thread_for_each_core_of_the_fastest_kind() {
        assert_eq!(
            threads(&cores(
                &[1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                18
            )),
            6
        );
        assert_eq!(
            threads(&cores(&[381, 381, 381, 381, 1024, 1024, 1024, 1024], 8)),
            4
        );
    }

    #[test]
    fn every_core_when_the_processor_has_one_kind() {
        assert_eq!(threads(&cores(&[0; 8], 16)), 8);
    }

    #[test]
    fn half_the_logical_processors_when_the_cores_are_unknown() {
        assert_eq!(threads(&cores(&[], 16)), 8);
        assert_eq!(threads(&cores(&[], 5)), 2);
    }

    #[test]
    fn every_logical_processor_on_a_small_machine_with_unknown_cores() {
        assert_eq!(threads(&cores(&[], 4)), 4);
        assert_eq!(threads(&cores(&[], 1)), 1);
    }

    #[test]
    fn never_more_threads_than_processors_the_process_may_run_on() {
        assert_eq!(threads(&cores(&[0; 8], 4)), 4);
    }

    #[test]
    fn at_least_one_thread_whatever_the_system_says() {
        assert_eq!(threads(&cores(&[], 0)), 1);
    }

    #[test]
    fn this_machine_is_described_with_at_least_one_processor() {
        let cores = detect();
        assert!(cores.usable >= 1, "{cores:?}");
        assert!(cores.classes.len() <= cores.usable, "{cores:?}");
    }

    mod sysfs {
        use super::super::sysfs::{classes, list};
        use std::collections::HashMap;

        fn reader(files: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
            let files: HashMap<String, String> = files
                .iter()
                .map(|(path, text)| (path.to_string(), format!("{text}\n")))
                .collect();
            move |path: &str| files.get(path).cloned()
        }

        fn cpu(n: usize, file: &str) -> String {
            format!("/sys/devices/system/cpu/cpu{n}/{file}")
        }

        #[test]
        fn a_list_names_ranges_and_single_processors() {
            assert_eq!(list("0-3,8,10-11\n"), vec![0, 1, 2, 3, 8, 10, 11]);
            assert_eq!(list(""), Vec::<usize>::new());
        }

        #[test]
        fn the_threads_of_one_core_count_once() {
            let mut files = vec![(
                "/sys/devices/system/cpu/online".to_string(),
                "0-7".to_string(),
            )];
            for n in 0..8 {
                files.push((
                    cpu(n, "topology/core_cpus_list"),
                    format!("{}-{}", n / 2 * 2, n / 2 * 2 + 1),
                ));
            }
            let files: Vec<(&str, &str)> = files
                .iter()
                .map(|(p, t)| (p.as_str(), t.as_str()))
                .collect();
            assert_eq!(classes(&reader(&files)), vec![0; 4]);
        }

        #[test]
        fn arm_cores_are_rated_by_their_capacity() {
            let mut files = vec![(
                "/sys/devices/system/cpu/online".to_string(),
                "0-7".to_string(),
            )];
            for n in 0..8 {
                files.push((cpu(n, "topology/core_cpus_list"), n.to_string()));
                files.push((
                    cpu(n, "cpu_capacity"),
                    if n < 4 { "381" } else { "1024" }.to_string(),
                ));
            }
            let files: Vec<(&str, &str)> = files
                .iter()
                .map(|(p, t)| (p.as_str(), t.as_str()))
                .collect();
            assert_eq!(
                classes(&reader(&files)),
                vec![381, 381, 381, 381, 1024, 1024, 1024, 1024]
            );
        }

        #[test]
        fn intel_performance_cores_are_those_of_the_cpu_core_device() {
            let mut files = vec![
                (
                    "/sys/devices/system/cpu/online".to_string(),
                    "0-23".to_string(),
                ),
                ("/sys/devices/cpu_core/cpus".to_string(), "0-15".to_string()),
            ];
            for n in 0..16 {
                files.push((
                    cpu(n, "topology/thread_siblings_list"),
                    format!("{}-{}", n / 2 * 2, n / 2 * 2 + 1),
                ));
            }
            for n in 16..24 {
                files.push((cpu(n, "topology/thread_siblings_list"), n.to_string()));
            }
            let files: Vec<(&str, &str)> = files
                .iter()
                .map(|(p, t)| (p.as_str(), t.as_str()))
                .collect();
            let mut expected = vec![1; 8];
            expected.extend([0; 8]);
            assert_eq!(classes(&reader(&files)), expected);
        }

        #[test]
        fn a_processor_without_a_topology_is_not_described() {
            let files = [("/sys/devices/system/cpu/online", "0-3")];
            assert_eq!(classes(&reader(&files)), Vec::<u32>::new());
        }
    }
}
