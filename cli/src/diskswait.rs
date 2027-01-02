//! `disks-wait` (F120, D04.7): the live medium waits for the disks that are on their way before it
//! says that there is no data disk. Another name of `rang` (`bin/rang.rs`), for the service
//! `os-data`, on the medium only.
//!
//! The kernel finds disks while the boot goes on. udev loads the drivers of the controllers in the
//! background; what is plugged into a USB controller is looked at some tenths of a second after
//! it, and a USB disk is asked for its size only a second or more later (`usb_storage.delay_use`).
//! Who looks once may look too early, and then the home is in memory and gone at the restart.
//!
//! So this looks in /sys for what has been announced and is not a disk yet (`Sys::coming`), and
//! returns as soon as there is no such thing. A machine with nothing on its way does not wait at
//! all; what will never be a disk (a controller without a driver here, a card reader without a
//! card) is not waited for, or for `AT_MOST` if nothing tells it apart.
//!
//! Exit status: 0 something was on its way, look again; 1 nothing was; 2 usage.
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const NAME: &str = "disks-wait";

const AT_MOST: Duration = Duration::from_secs(10);
/// "No such device or address".
const ENXIO: i32 = 6;
const AGAIN: Duration = Duration::from_millis(50);
/// A hub or a USB disk that is there for less time than this can still have something to say.
const YOUNG_MS: u64 = 1000;
/// The kernel has configured what was plugged into a hub at the start by this age of the hub, or it
/// most likely will not: a port can stay in a state of `between` for good, with nothing in it.
const PORTS_MS: u64 = 2000;

pub fn run(args: &[String], err: &mut dyn Write) -> u8 {
    if !args.is_empty() {
        let _ = writeln!(err, "usage: {NAME}");
        return 2;
    }
    let sys = Sys { root: PathBuf::from("/") };
    let began = Instant::now();
    wait(&mut || sys.coming(), &mut || began.elapsed(), &mut || std::thread::sleep(AGAIN), err)
}

fn wait(coming: &mut dyn FnMut() -> Option<String>, elapsed: &mut dyn FnMut() -> Duration, pause: &mut dyn FnMut(), err: &mut dyn Write) -> u8 {
    let Some(mut what) = coming() else { return 1 };
    while elapsed() < AT_MOST {
        pause();
        match coming() {
            Some(now) => what = now,
            None => return 0,
        }
    }
    let _ = writeln!(err, "{NAME}: not ready after {} s: {what}", AT_MOST.as_secs());
    0
}

struct Sys {
    /// `/`, or the made-up one of a test.
    root: PathBuf,
}

/// The content of a file of /sys, without the end of its line. `None`: it is not there, or the
/// device went away while it was read.
fn word(dir: &Path, name: &str) -> Option<String> {
    Some(fs::read_to_string(dir.join(name)).ok()?.trim().to_string())
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    all.sort();
    all
}

fn named(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    entries(dir).into_iter().filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(prefix))).collect()
}

impl Sys {
    /// Something that can become a disk in a moment, in words; `None` when there is none.
    fn coming(&self) -> Option<String> {
        self.controller().or_else(|| self.usb())
    }

    /// A controller of disks or of USB that udev has not finished with. Without work left to udev
    /// a controller stays what it is.
    fn controller(&self) -> Option<String> {
        if !self.udev_works() {
            return None;
        }
        let bus = |name: &str| entries(&self.root.join("sys/bus").join(name).join("devices"));
        let pci = bus("pci").into_iter().filter(|d| !d.join("driver").exists() && word(d, "class").is_some_and(|c| c.starts_with("0x01") || c.starts_with("0x0c03")));
        let virtio = bus("virtio").into_iter().filter(|d| !self.disks_of(d) && word(d, "device").is_some_and(|id| id == "0x0002"));
        let nvme = entries(&self.root.join("sys/class/nvme")).into_iter().filter(|d| !named(d, "nvme").iter().any(|n| n.join("size").exists() && self.opens(n)));
        let first = pci.chain(virtio).chain(nvme).next()?;
        Some(format!("the controller {}", first.file_name()?.to_string_lossy()))
    }

    /// udev has this file as long as it has work left.
    fn udev_works(&self) -> bool {
        self.root.join("run/udev/queue").exists()
    }

    fn usb(&self) -> Option<String> {
        let all = entries(&self.root.join("sys/bus/usb/devices"));
        for intf in all.iter().filter(|d| d.join("bInterfaceClass").exists()) {
            let name = || intf.file_name().unwrap_or_default().to_string_lossy().into_owned();
            // `..` is that of the device the link leads to: the whole USB device.
            let younger = |than: u64| word(&intf.join("../power"), "connected_duration").and_then(|ms| ms.parse().ok()).is_some_and(|ms: u64| ms < than);
            match word(intf, "bInterfaceClass").as_deref() {
                Some("09") if younger(YOUNG_MS) => return Some(format!("what is plugged into the USB hub {}", name())),
                Some("09") if younger(PORTS_MS) => {
                    if let Some(port) = entries(intf).iter().find(|p| word(p, "state").is_some_and(|s| between(&s))) {
                        return Some(format!("the USB device at {}", port.file_name()?.to_string_lossy()));
                    }
                }
                Some("08") if younger(YOUNG_MS) || (intf.join("driver").exists() || self.udev_works()) && !self.asked(intf) => return Some(format!("the USB disk {}", name())),
                _ => {}
            }
        }
        None
    }

    /// Has the kernel asked what hangs on this storage device, and made the disks of it? A disk is a
    /// unit of type 0; the others (the CD of a modem) are none.
    fn asked(&self, intf: &Path) -> bool {
        let units: Vec<PathBuf> = named(intf, "host").iter().flat_map(|h| named(h, "target")).flat_map(|t| entries(&t)).filter(|u| u.join("type").exists()).collect();
        !units.is_empty() && units.iter().all(|u| word(u, "type").as_deref() != Some("0") || self.disks_of(u))
    }

    /// There are disks of this device, and who looks for one now can read it.
    fn disks_of(&self, device: &Path) -> bool {
        let disks = entries(&device.join("block"));
        !disks.is_empty() && disks.iter().all(|d| self.opens(d))
    }

    /// The kernel shows a disk in /sys first, then makes its name in /dev, and for some milliseconds
    /// more, 138 on a slow machine, that name is of no device: ENXIO (F179). Any other answer is one
    /// of the disk itself, a card reader without a card among them.
    fn opens(&self, disk: &Path) -> bool {
        let name = self.root.join("dev").join(disk.file_name().unwrap_or_default());
        let opened = fs::File::open(name);
        !opened.is_err_and(|e| e.kind() == ErrorKind::NotFound || e.raw_os_error() == Some(ENXIO))
    }
}

/// The states of a port whose device the kernel has not finished with (`usb_state_string`).
fn between(state: &str) -> bool {
    matches!(state, "attached" | "powered" | "reconnecting" | "unauthenticated" | "default" | "addressed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;

    struct Made(Sys);

    impl Made {
        fn new(name: &str) -> Made {
            let root = std::env::temp_dir().join(format!("disks-wait-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Made(Sys { root })
        }
        fn put(&self, path: &str, text: &str) -> &Made {
            let path = self.0.root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("{text}\n")).unwrap();
            self
        }
        fn gone(&self, path: &str) -> &Made {
            let path = self.0.root.join(path);
            if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) }.unwrap();
            self
        }
        /// A USB device with one interface, as the kernel has them: the device in /sys/devices,
        /// both in /sys/bus as links.
        fn usb(&self, device: &str, class: &str, age: &str) -> String {
            let intf = format!("{}:1.0", device.strip_prefix("usb").map_or(device.to_string(), |n| format!("{n}-0")));
            let real = format!("sys/devices/{device}");
            self.put(&format!("{real}/power/connected_duration"), age).put(&format!("{real}/{intf}/bInterfaceClass"), class);
            let bus = self.0.root.join("sys/bus/usb/devices");
            fs::create_dir_all(&bus).unwrap();
            symlink(self.0.root.join(&real), bus.join(device)).unwrap();
            symlink(self.0.root.join(&real).join(&intf), bus.join(&intf)).unwrap();
            format!("{real}/{intf}")
        }
        fn coming(&self) -> Option<String> {
            self.0.coming()
        }
    }

    impl Drop for Made {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.root);
        }
    }

    #[test]
    fn nothing_is_on_its_way_in_a_machine_without_usb() {
        assert_eq!(Made::new("none").coming(), None);
    }

    #[test]
    fn a_usb_disk_from_its_controller_to_its_block_device() {
        let m = Made::new("stick");
        let hub = m.usb("usb2", "09", "30");
        assert_eq!(m.coming().unwrap(), "what is plugged into the USB hub 2-0:1.0");
        m.put("sys/devices/usb2/power/connected_duration", "1000").put(&format!("{hub}/usb2-port1/state"), "not attached");
        assert_eq!(m.coming(), None);
        for state in ["attached", "powered", "default", "addressed"] {
            m.put(&format!("{hub}/usb2-port1/state"), state).put("sys/devices/usb2/power/connected_duration", "1999");
            assert_eq!(m.coming().unwrap(), "the USB device at usb2-port1", "{state}");
            m.put("sys/devices/usb2/power/connected_duration", "2000");
            assert_eq!(m.coming(), None, "a port that stays {state} holds no boot up");
        }
        m.put(&format!("{hub}/usb2-port1/state"), "configured");
        let stick = m.usb("2-1", "08", "10");
        assert_eq!(m.coming().unwrap(), "the USB disk 2-1:1.0");
        // Not young any more, and its driver has not asked it.
        m.put("sys/devices/2-1/power/connected_duration", "4000");
        assert_eq!(m.coming(), None, "no driver takes it");
        m.put("run/udev/queue", "");
        assert_eq!(m.coming().unwrap(), "the USB disk 2-1:1.0", "udev may still load its driver");
        m.gone("run/udev/queue");
        m.put(&format!("{stick}/driver/x"), "").put(&format!("{stick}/host6/x"), "");
        assert!(m.coming().is_some());
        let unit = format!("{stick}/host6/target6:0:0/6:0:0:0");
        m.put(&format!("{unit}/type"), "0");
        assert!(m.coming().is_some());
        m.put(&format!("{unit}/block/sda/size"), "131072");
        assert!(m.coming().is_some(), "it has no name in /dev yet");
        // A name that opens as that of a disk does before the kernel has finished with it: ENXIO.
        let name = m.0.root.join("dev/sda");
        fs::create_dir_all(name.parent().unwrap()).unwrap();
        let early = UnixListener::bind(&name).unwrap();
        assert_eq!(fs::File::open(&name).unwrap_err().raw_os_error(), Some(ENXIO));
        assert!(m.coming().is_some(), "and then one that is of no device");
        drop(early);
        m.gone("dev/sda").put("dev/sda", "");
        assert_eq!(m.coming(), None);
    }

    #[test]
    fn a_unit_that_is_no_disk_is_not_waited_for_and_a_second_disk_is() {
        let m = Made::new("units");
        let intf = m.usb("1-1", "08", "9000");
        m.put(&format!("{intf}/driver/x"), "").put(&format!("{intf}/host3/target3:0:0/3:0:0:0/type"), "5");
        assert_eq!(m.coming(), None);
        m.put(&format!("{intf}/host3/target3:0:0/3:0:0:1/type"), "0");
        assert!(m.coming().is_some());
    }

    #[test]
    fn a_keyboard_is_nothing_to_wait_for() {
        let m = Made::new("keyboard");
        m.usb("1-2", "03", "5");
        assert_eq!(m.coming(), None);
    }

    #[test]
    fn a_controller_counts_while_udev_works() {
        let m = Made::new("controller");
        m.put("sys/bus/pci/devices/0000:00:1f.2/class", "0x010601");
        m.put("sys/bus/pci/devices/0000:00:02.0/class", "0x030000");
        assert_eq!(m.coming(), None, "udev has nothing to do: there is no driver for it here");
        m.put("run/udev/queue", "");
        assert_eq!(m.coming().unwrap(), "the controller 0000:00:1f.2");
        m.put("sys/bus/pci/devices/0000:00:1f.2/driver/x", "");
        assert_eq!(m.coming(), None, "a graphics card is no disk");
        m.put("sys/bus/pci/devices/0000:00:14.0/class", "0x0c0330");
        assert_eq!(m.coming().unwrap(), "the controller 0000:00:14.0");
        m.gone("sys/bus/pci/devices/0000:00:14.0");
        m.put("sys/class/nvme/nvme0/state", "connecting");
        assert_eq!(m.coming().unwrap(), "the controller nvme0");
        m.put("sys/class/nvme/nvme0/nvme0n1/size", "1000");
        assert_eq!(m.coming().unwrap(), "the controller nvme0");
        m.put("dev/nvme0n1", "");
        assert_eq!(m.coming(), None);
        m.put("sys/bus/virtio/devices/virtio0/device", "0x0001").put("sys/bus/virtio/devices/virtio1/device", "0x0002");
        assert_eq!(m.coming().unwrap(), "the controller virtio1");
        m.put("sys/bus/virtio/devices/virtio1/block/vda/size", "1000");
        assert_eq!(m.coming().unwrap(), "the controller virtio1");
        m.put("dev/vda", "");
        assert_eq!(m.coming(), None);
    }

    /// What `wait` does when something is on its way for so many of its looks, one each second.
    fn waited(looks: u64) -> (u8, u64, String) {
        let (said, seconds) = (&mut Vec::new(), std::cell::Cell::new(0));
        let status = wait(&mut || (seconds.get() < looks).then(|| format!("disk {}", seconds.get())), &mut || Duration::from_secs(seconds.get()), &mut || seconds.set(seconds.get() + 1), said);
        (status, seconds.get(), String::from_utf8(said.clone()).unwrap())
    }

    #[test]
    fn it_waits_as_long_as_needed_and_ten_seconds_at_most() {
        assert_eq!(waited(0), (1, 0, String::new()));
        assert_eq!(waited(3), (0, 3, String::new()));
        assert_eq!(waited(99), (0, 10, "disks-wait: not ready after 10 s: disk 10\n".into()));
    }

    #[test]
    fn it_takes_no_argument() {
        let mut err = Vec::new();
        assert_eq!(run(&["x".into()], &mut err), 2);
        assert_eq!(err, b"usage: disks-wait\n");
    }
}
