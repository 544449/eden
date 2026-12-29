//! OURS, beyond the client: how much of the graphics card's memory is left
//! for Eden, asked before a map is built. A card other programs have filled
//! ends Eden inside the driver, so the player is told beforehand.
//!
//! The driver's own answer (`VK_EXT_memory_budget`) counts the other programs
//! on some systems only: on Windows an AMD card names the same budget however
//! full it is. There the system's counters are asked too, and the smaller
//! answer holds.

use std::sync::Arc;

use ash::vk;
use vulkano::{
    Version, VulkanObject,
    device::physical::{PhysicalDevice, PhysicalDeviceType},
    memory::MemoryHeapFlags,
};

use crate::device::{HwClass, RenderDevice, hw_class};

#[cfg(windows)]
mod windows;

/// The card's own memory, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardMemory {
    /// All of it.
    pub size: u64,
    /// What the other programs leave: Eden's own use is part of it.
    pub left: u64,
}

/// What must be left for Eden. A map takes about 3 GB in a large window, and
/// a 16 GB card failed with about 3.5 GB left for Eden, not with 5.
const WANTED: u64 = 4 << 30;

impl CardMemory {
    /// Whether the other programs leave too little of the card for a map. Of
    /// a small card half is enough: there Eden's settings are lower, and the
    /// player could close nothing that helps.
    #[must_use]
    pub fn is_short(self) -> bool {
        self.left < WANTED.min(self.size >> 1)
    }
}

/// Asks one card for its memory, from any thread.
#[derive(Clone, Debug)]
pub struct CardProbe(Arc<PhysicalDevice>);

impl RenderDevice {
    /// The probe of this device's card.
    #[must_use]
    pub fn card_probe(&self) -> CardProbe {
        CardProbe(Arc::clone(self.device().physical_device()))
    }
}

impl CardProbe {
    /// The memory of the card's largest heap of its own; `None` where neither
    /// the driver nor the system tells, and for a chip that shares the
    /// computer's memory: the small part it has as its own is always full. The
    /// system's first answer can take a while: not for the frame thread.
    #[must_use]
    pub fn ask(&self) -> Option<CardMemory> {
        if self.0.properties().device_type != PhysicalDeviceType::DiscreteGpu {
            return None;
        }
        let (index, size) = own_heap(&self.0)?;
        let told = driver_tells(&self.0, index).map(|told| told.budget);
        let left = [told, system_left(&self.0, size)];
        let left = left.into_iter().flatten().min()?;
        Some(CardMemory { size, left })
    }

    /// What Eden uses of the card and may use, at once; `None` where the
    /// driver does not tell.
    #[must_use]
    pub fn usage(&self) -> Option<CardUse> {
        driver_tells(&self.0, own_heap(&self.0)?.0)
    }

    /// What the card is, at once.
    #[must_use]
    pub fn facts(&self) -> CardFacts {
        let properties = self.0.properties();
        let driver = [&properties.driver_name, &properties.driver_info]
            .into_iter()
            .flatten()
            .flat_map(|text| [text.as_str(), " "])
            .collect::<String>();
        CardFacts {
            name: properties.device_name.clone(),
            class: class_of(&self.0),
            driver: format!("{driver}({:#x})", properties.driver_version),
            memory: own_heap(&self.0).map_or(0, |(_, size)| size),
        }
    }
}

/// Eden's part of a card's memory, bytes, as the driver tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardUse {
    /// What Eden has taken.
    pub used: u64,
    /// What it may take before the driver moves its memory off the card.
    pub budget: u64,
}

impl CardUse {
    /// Whether Eden has taken more than the card holds for it.
    #[must_use]
    pub const fn is_over(self) -> bool {
        self.used > self.budget
    }
}

/// The largest heap of the card's own: its index and size.
fn own_heap(physical: &PhysicalDevice) -> Option<(usize, u64)> {
    physical
        .memory_properties()
        .memory_heaps
        .iter()
        .enumerate()
        .filter(|(_, heap)| heap.flags.intersects(MemoryHeapFlags::DEVICE_LOCAL))
        .map(|(index, heap)| (index, heap.size))
        .max_by_key(|&(_, size)| size)
}

/// The class of `physical`.
pub(crate) fn class_of(physical: &PhysicalDevice) -> HwClass {
    hw_class(
        physical.properties().device_type,
        physical.supported_extensions().khr_portability_subset,
        own_heap(physical).map_or(0, |(_, size)| size),
    )
}

/// What a card is, for a bug report. Nothing that tells one card from another
/// of its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardFacts {
    /// Its name, as the driver gives it.
    pub name: String,
    /// Discrete, a small one, integrated or a phone's.
    pub class: HwClass,
    /// The driver's name and version as it writes them, where it does, then
    /// the version's number.
    pub driver: String,
    /// Its largest heap of its own, bytes.
    pub memory: u64,
}

/// The driver's budget for heap `index`, and what Eden uses of it.
fn driver_tells(physical: &PhysicalDevice, index: usize) -> Option<CardUse> {
    let instance = physical.instance();
    if !physical.supported_extensions().ext_memory_budget
        || instance.api_version() < Version::V1_1
        || physical.api_version() < Version::V1_1
    {
        return None;
    }
    let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
    // SAFETY: the handle is `instance`'s, both are of Vulkan 1.1, whose
    // function this is, and the device has the extension of the one chained
    // structure. Both structures outlive the call.
    unsafe {
        (instance.fns().v1_1.get_physical_device_memory_properties2)(
            physical.handle(),
            &raw mut properties,
        );
    }
    // A driver that tells nothing of a heap leaves it 0.
    Some(CardUse {
        used: *budget.heap_usage.get(index)?,
        budget: budget.heap_budget.get(index).copied().filter(|&b| b > 0)?,
    })
}

/// `size` without what the system counts for the other programs.
#[cfg(windows)]
fn system_left(physical: &PhysicalDevice, size: u64) -> Option<u64> {
    let properties = physical.properties();
    let card = properties
        .device_luid
        .filter(|_| properties.device_luid_valid == Some(true))?;
    let used = windows::used(card)?;
    Some(size.saturating_sub(used.all.saturating_sub(used.own)))
}

/// Elsewhere the driver's budget counts the other programs.
#[cfg(not(windows))]
const fn system_left(_: &PhysicalDevice, _: u64) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::{CardMemory, PhysicalDeviceType};

    const GB: u64 = 1 << 30;

    /// A card is short by what others leave of it, not by its own size.
    ///
    /// Fails when `WANTED` alone is asked, whatever the card's size.
    #[test]
    fn a_card_is_short_when_others_fill_it() {
        let short = |size: u64, left| {
            let size = size * GB;
            CardMemory { size, left }.is_short()
        };
        assert!(!short(16, 15 * GB) && !short(16, 4 * GB));
        assert!(short(16, 4 * GB - 1) && short(16, 0));
        assert!(!short(2, GB) && short(2, GB - 1));
        assert!(!short(6, 3 * GB));
    }

    /// The card answers, within its size.
    #[test]
    fn the_card_tells_its_memory() {
        let Some(device) = crate::gpu_tests::device_or_skip("the card's memory") else {
            return;
        };
        let physical = device.device().physical_device();
        let told = physical.supported_extensions().ext_memory_budget
            && physical.properties().device_type == PhysicalDeviceType::DiscreteGpu;
        let memory = device.card_probe().ask();
        assert!(memory.is_some() || !told);
        if let Some(memory) = memory {
            assert!(memory.left > 0 && memory.left <= memory.size, "{memory:?}");
        }
    }
}
