//! What the computer is made of, for a bug report: the processor's name, its
//! logical cores and the system's memory. Nothing that tells one computer or
//! its user from another: no name, no serial number.
//!
//! Eden-original; no reference-project provenance.

/// The computer's parts; `None` where the system does not tell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    /// The processor's name as its maker writes it.
    pub processor: Option<String>,
    /// The logical cores this process may use.
    pub cores: Option<usize>,
    /// The system's memory, bytes.
    pub memory: Option<u64>,
}

impl Machine {
    /// This computer's.
    #[must_use]
    pub fn read() -> Self {
        Self {
            processor: processor(),
            cores: std::thread::available_parallelism()
                .ok()
                .map(std::num::NonZeroUsize::get),
            memory: memory(),
        }
    }
}

/// The processor's brand text: 48 bytes over three leaves.
#[cfg(target_arch = "x86_64")]
fn processor() -> Option<String> {
    use std::arch::x86_64::__cpuid;

    /// The leaf that tells the last extended one.
    const EXTENDED: u32 = 0x8000_0000;
    /// The brand text's leaves.
    const BRAND: std::ops::RangeInclusive<u32> = 0x8000_0002..=0x8000_0004;

    if __cpuid(EXTENDED).eax < *BRAND.end() {
        return None;
    }
    let bytes: Vec<u8> = BRAND
        .map(__cpuid)
        .flat_map(|r| [r.eax, r.ebx, r.ecx, r.edx])
        .flat_map(u32::to_le_bytes)
        .take_while(|&b| b != 0)
        .collect();
    one_line(&String::from_utf8_lossy(&bytes))
}

/// Elsewhere the kernel's list names it, on some systems.
#[cfg(not(target_arch = "x86_64"))]
fn processor() -> Option<String> {
    let list = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    ["model name", "Hardware"]
        .iter()
        .find_map(|key| one_line(field(&list, key)?))
}

/// The memory installed that the system can use.
#[cfg(windows)]
fn memory() -> Option<u64> {
    winsafe::GlobalMemoryStatusEx().ok().map(|m| m.ullTotalPhys)
}

/// The kernel's total, which it gives in KiB.
#[cfg(not(windows))]
fn memory() -> Option<u64> {
    let list = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kib = field(&list, "MemTotal")?.split_whitespace().next()?;
    kib.parse::<u64>().ok()?.checked_mul(1024)
}

/// The value of the first `key: value` line of `list` with exactly `key`: the
/// same list can hold the computer's serial number.
#[cfg(any(test, not(windows), not(target_arch = "x86_64")))]
fn field<'a>(list: &'a str, key: &str) -> Option<&'a str> {
    list.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim() == key)
        .map(|(_, value)| value.trim())
}

/// `text` with single spaces; `None` when nothing is left.
fn one_line(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::{Machine, field, one_line};

    /// Only the asked line is read, never the serial number beside it.
    ///
    /// Fails if a key is matched by `starts_with`.
    #[test]
    fn a_kernel_list_gives_the_asked_line_alone() {
        let list = "Hardware rev\t: 7\nHardware\t: Some Chip\nSerial\t\t: 00c0ffee\n";
        assert_eq!(field(list, "Hardware"), Some("Some Chip"));
        assert_eq!(field(list, "model name"), None);
        assert_eq!(one_line("  A  CPU   3 GHz "), Some("A CPU 3 GHz".into()));
        assert_eq!(one_line("  "), None);
    }

    /// This computer tells what it can.
    #[test]
    fn this_computer_tells_its_parts() {
        let machine = Machine::read();
        assert!(machine.cores.is_some_and(|n| n > 0));
        #[cfg(windows)]
        assert!(machine.memory.is_some_and(|m| m > 1 << 30));
        #[cfg(target_arch = "x86_64")]
        assert!(machine.processor.is_some());
    }
}
