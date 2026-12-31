//! What this computer runs on and how warm it is: battery, power supply, heat, graphics cards.
//!
//! What cannot be read is None and stays "not known" all the way to the screen. It is never taken
//! for good news: a computer whose heat nobody knows is not called cool.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Most graphics cards one computer reports.
pub const MOST_CARDS: usize = 8;
const NAME: usize = 60;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Heat {
    /// No sensor answered.
    #[default]
    Unknown,
    Normal,
    /// Close to where the hardware slows itself.
    Warm,
    /// At that point, or the system says it is slowing itself.
    Hot,
}

/// Battery and mains.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supply {
    /// Whether there is a battery. None: not known.
    #[serde(default)]
    pub battery: Option<bool>,
    #[serde(default)]
    pub percent: Option<u8>,
    #[serde(default)]
    pub on_battery: Option<bool>,
    /// The system's own power saving is on.
    #[serde(default)]
    pub saver: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub name: String,
    #[serde(default)]
    pub total_mb: u64,
    /// None: the driver does not say.
    #[serde(default)]
    pub free_mb: Option<u64>,
    #[serde(default)]
    pub celsius: Option<u16>,
    #[serde(default)]
    pub watts: Option<u16>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reading {
    #[serde(default)]
    pub supply: Supply,
    #[serde(default)]
    pub heat: Heat,
    /// The warmest sensor.
    #[serde(default)]
    pub celsius: Option<u16>,
    /// What the battery gives now, while it does.
    #[serde(default)]
    pub watts: Option<u16>,
    #[serde(default)]
    pub cards: Vec<Card>,
}

impl Supply {
    /// `pmset -g batt` and `pmset -g` on a Mac.
    fn from_mac(batteries: &str, settings: &str) -> Self {
        let line = batteries.lines().find(|line| line.contains("InternalBattery"));
        Supply {
            battery: (!batteries.trim().is_empty()).then_some(line.is_some()),
            percent: line.and_then(|line| {
                let before = &line[..line.find('%')?];
                before[before.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |at| at + 1)..].parse().ok()
            }).filter(|percent| *percent <= 100),
            on_battery: if batteries.contains("'Battery Power'") { Some(true) } else if batteries.contains("'AC Power'") { Some(false) } else { None },
            saver: settings.lines().find_map(|line| {
                let mut words = line.split_whitespace();
                matches!(words.next()?, "lowpowermode" | "powermode").then(|| words.next() == Some("1"))
            }),
        }
    }

    /// `/sys/class/power_supply` on Linux, and what the battery gives in watts. None when the
    /// folder is not there: then the kernel does not say, as in most virtual machines.
    fn from_linux(folder: &Path) -> Option<(Self, Option<u16>)> {
        let text = |path: &Path, name: &str| std::fs::read_to_string(path.join(name)).ok().map(|text| text.trim().to_string());
        let number = |path: &Path, name: &str| text(path, name).and_then(|text| text.parse::<i64>().ok());
        let (mut percents, mut discharging, mut mains, mut microwatts) = (Vec::new(), false, None, 0u64);
        for path in std::fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()) {
            match text(&path, "type").as_deref() {
                // A mouse or a headset has a battery too, and says that it is a device's.
                Some("Battery") if text(&path, "scope").as_deref() != Some("Device") => {
                    if let Some(percent) = number(&path, "capacity").filter(|percent| (0..=100).contains(percent)) {
                        percents.push(percent as u64);
                    }
                    if text(&path, "status").as_deref() == Some("Discharging") {
                        discharging = true;
                        let power = match number(&path, "power_now") {
                            None => number(&path, "current_now").zip(number(&path, "voltage_now")).and_then(|(current, voltage)| current.checked_mul(voltage)).map(|product| product / 1_000_000),
                            given => given,
                        };
                        microwatts += power.unwrap_or(0).unsigned_abs();
                    }
                    if percents.is_empty() && number(&path, "present") != Some(0) { percents.push(u64::MAX); }
                }
                Some("Mains") => mains = Some(mains == Some(true) || number(&path, "online") == Some(1)),
                _ => {}
            }
        }
        let has = !percents.is_empty();
        percents.retain(|percent| *percent <= 100);
        Some((Supply {
            battery: Some(has),
            percent: (!percents.is_empty()).then(|| (percents.iter().sum::<u64>() / percents.len() as u64) as u8),
            on_battery: if has { Some(discharging && mains != Some(true)) } else { Some(false) },
            saver: None,
        }, (microwatts >= 500_000).then(|| (microwatts / 1_000_000).clamp(1, 2_000) as u16)))
    }
}

/// How warm the computer is, from each sensor's reading and the point where it slows itself.
fn heat_of(sensors: &[(f32, Option<f32>)]) -> (Heat, Option<u16>) {
    // A sensor that reads nothing says 0 or something no computer survives.
    let real: Vec<_> = sensors.iter().filter(|(now, _)| (1.0..=125.0).contains(now)).collect();
    let heat = real.iter().map(|(now, limit)| {
        let limit = limit.filter(|limit| (60.0..=125.0).contains(limit)).unwrap_or(100.0);
        if *now >= limit - 5.0 { 2 } else if *now >= limit - 15.0 { 1 } else { 0 }
    }).max();
    let warmest = real.iter().map(|(now, _)| now.round() as u16).max();
    (match heat { None => Heat::Unknown, Some(0) => Heat::Normal, Some(1) => Heat::Warm, _ => Heat::Hot }, warmest)
}

/// `pmset -g therm`: under 100 the Mac slows its processor. A Mac that never had to says so in words.
fn mac_heat(text: &str) -> Heat {
    let limit = text.lines().filter(|line| line.contains("CPU_Speed_Limit")).find_map(|line| line.split('=').nth(1)?.trim().parse::<u32>().ok());
    match limit {
        Some(limit) if limit < 100 => Heat::Hot,
        Some(_) => Heat::Normal,
        None if text.contains("No thermal warning level has been recorded") => Heat::Normal,
        None => Heat::Unknown,
    }
}

const CARD_QUERY: [&str; 2] = ["--query-gpu=name,memory.total,memory.free,temperature.gpu,power.draw", "--format=csv,noheader,nounits"];

fn cards_of(output: &str) -> Vec<Card> {
    output.lines().filter_map(|line| {
        // From the right: a card's name may hold a comma.
        let mut parts = line.rsplitn(5, ',').map(str::trim);
        let watts = parts.next()?.parse::<f32>().ok().map(|watts| watts.round() as u16);
        let celsius = parts.next()?.parse().ok();
        let free_mb = parts.next()?.parse().ok();
        let total_mb = parts.next()?.parse().ok()?;
        Some(Card { name: parts.next()?.to_string(), total_mb, free_mb, celsius, watts })
    }).take(MOST_CARDS).collect()
}

/// The AMD cards that Linux lists under `/sys/class/drm`.
fn amd_cards(drm: &Path) -> Vec<Card> {
    let megabytes = |path: &Path, name: &str| std::fs::read_to_string(path.join("device").join(name)).ok()?.trim().parse::<u64>().ok().map(|bytes| bytes >> 20);
    let mut paths: Vec<_> = std::fs::read_dir(drm).into_iter().flatten().flatten().map(|entry| entry.path())
        .filter(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("card") && !name.contains('-'))).collect();
    paths.sort();
    paths.iter().filter_map(|path| {
        let total_mb = megabytes(path, "mem_info_vram_total").filter(|total| *total > 0)?;
        Some(Card { name: "AMD graphics".into(), total_mb, free_mb: megabytes(path, "mem_info_vram_used").map(|used| total_mb.saturating_sub(used)), ..Card::default() })
    }).take(MOST_CARDS).collect()
}

fn output_of(program: &str, args: &[&str]) -> Option<String> {
    crate::ci::run_with_timeout(Path::new(program), &std::env::temp_dir(), args, Duration::from_secs(5)).ok()
}

/// Asked again only every ten minutes on a computer that has no such program.
fn nvidia_cards() -> Vec<Card> {
    static MISSING: Mutex<Option<Instant>> = Mutex::new(None);
    let mut missing = MISSING.lock().unwrap_or_else(|e| e.into_inner());
    if missing.is_some_and(|at| at.elapsed() < Duration::from_secs(600)) {
        return Vec::new();
    }
    match output_of("nvidia-smi", &CARD_QUERY) {
        Some(output) => { *missing = None; cards_of(&output) }
        None => { *missing = Some(Instant::now()); Vec::new() }
    }
}

/// Reads everything now. It starts small programs on some systems, so not on a thread that must
/// not wait.
pub fn read() -> Reading {
    let mac = std::env::consts::OS == "macos";
    let (supply, watts) = if mac {
        (Supply::from_mac(&output_of("/usr/bin/pmset", &["-g", "batt"]).unwrap_or_default(), &output_of("/usr/bin/pmset", &["-g"]).unwrap_or_default()), None)
    } else {
        Supply::from_linux(Path::new("/sys/class/power_supply")).or_else(|| Some((crate::device_power_os::supply()?, None))).unwrap_or_default()
    };
    let sensors: Vec<_> = sysinfo::Components::new_with_refreshed_list().map(|all| all.iter()
        .filter_map(|sensor| Some((sensor.temperature()?, sensor.critical()))).collect()).unwrap_or_default();
    let mut cards = nvidia_cards();
    if cards.is_empty() { cards = amd_cards(Path::new("/sys/class/drm")); }
    let (mut heat, celsius) = heat_of(&sensors);
    if mac {
        let said = mac_heat(&output_of("/usr/bin/pmset", &["-g", "therm"]).unwrap_or_default());
        if said == Heat::Hot || heat == Heat::Unknown { heat = said; }
    }
    Reading { supply, heat, celsius, watts, cards }
}

impl Reading {
    /// What another computer sent, cut to what a real one could say. Its words go on the screen.
    pub fn bounded(mut self) -> Self {
        self.supply.percent = self.supply.percent.map(|percent| percent.min(100));
        self.celsius = self.celsius.filter(|celsius| *celsius <= 150);
        self.watts = self.watts.filter(|watts| *watts <= 5_000);
        self.cards.truncate(MOST_CARDS);
        for card in &mut self.cards {
            card.name = card.name.chars().filter(|c| !c.is_control()).take(NAME).collect();
            card.total_mb = card.total_mb.min(16 << 20);
            card.free_mb = card.free_mb.map(|free| free.min(card.total_mb));
            card.celsius = card.celsius.filter(|celsius| *celsius <= 150);
            card.watts = card.watts.filter(|watts| *watts <= 5_000);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(folder: &Path, name: &str, files: &[(&str, &str)]) {
        let folder = folder.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        for (file, text) in files { std::fs::write(folder.join(file), format!("{text}\n")).unwrap(); }
    }

    #[test]
    fn linux_says_it_in_files() {
        let folder = crate::test_support::temp("power-supply");
        assert_eq!(Supply::from_linux(&folder.0.join("missing")), None, "a kernel that does not say is not a computer on mains");
        let (desktop, _) = Supply::from_linux(&folder.0).unwrap();
        assert_eq!(desktop, Supply { battery: Some(false), percent: None, on_battery: Some(false), saver: None });
        put(&folder.0, "BAT0", &[("type", "Battery"), ("capacity", "41"), ("status", "Discharging"), ("current_now", "1500000"), ("voltage_now", "12000000")]);
        put(&folder.0, "mouse", &[("type", "Battery"), ("scope", "Device"), ("capacity", "3"), ("status", "Discharging")]);
        put(&folder.0, "AC", &[("type", "Mains"), ("online", "0")]);
        let (laptop, watts) = Supply::from_linux(&folder.0).unwrap();
        assert_eq!((laptop.battery, laptop.percent, laptop.on_battery, watts), (Some(true), Some(41), Some(true), Some(18)));
        put(&folder.0, "AC", &[("online", "1")]);
        put(&folder.0, "BAT0", &[("status", "Charging")]);
        let (laptop, watts) = Supply::from_linux(&folder.0).unwrap();
        assert_eq!((laptop.on_battery, watts), (Some(false), None));
        // A battery that names no level is still a battery.
        std::fs::remove_file(folder.0.join("BAT0").join("capacity")).unwrap();
        let (laptop, _) = Supply::from_linux(&folder.0).unwrap();
        assert_eq!((laptop.battery, laptop.percent), (Some(true), None));
    }

    #[test]
    fn a_mac_says_it_in_words() {
        let on = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=4653155)\t85%; discharging; 4:38 remaining present: true\n";
        assert_eq!(Supply::from_mac(on, " lowpowermode         1\n"), Supply { battery: Some(true), percent: Some(85), on_battery: Some(true), saver: Some(true) });
        let desk = Supply::from_mac("Now drawing from 'AC Power'\n", " sleep 1\n");
        assert_eq!(desk, Supply { battery: Some(false), percent: None, on_battery: Some(false), saver: None });
        assert_eq!(Supply::from_mac("", ""), Supply::default());
        assert_eq!(mac_heat("CPU_Scheduler_Limit \t= 100\nCPU_Speed_Limit \t= 74\n"), Heat::Hot);
        assert_eq!(mac_heat("CPU_Speed_Limit \t= 100\n"), Heat::Normal);
        assert_eq!(mac_heat("Note: No thermal warning level has been recorded\n"), Heat::Normal);
        assert_eq!(mac_heat(""), Heat::Unknown);
    }

    #[test]
    fn heat_is_measured_against_each_sensors_own_limit() {
        assert_eq!(heat_of(&[]), (Heat::Unknown, None));
        assert_eq!(heat_of(&[(0.0, Some(100.0)), (250.0, None)]), (Heat::Unknown, None), "sensors that read nothing");
        assert_eq!(heat_of(&[(55.0, Some(100.0)), (48.0, None)]), (Heat::Normal, Some(55)));
        assert_eq!(heat_of(&[(72.0, Some(85.0))]), (Heat::Warm, Some(72)), "a disk is warm where a processor is not");
        assert_eq!(heat_of(&[(72.0, Some(100.0)), (96.0, Some(100.0))]), (Heat::Hot, Some(96)));
        assert_eq!(heat_of(&[(50.0, Some(0.0))]).0, Heat::Normal, "a limit that makes no sense is not used");
    }

    #[test]
    fn graphics_cards_are_read_from_their_drivers() {
        let cards = cards_of("Example, Ti 16GB, 16384, 12000, 61, 143.27\nOther, 8192, [N/A], [N/A], [N/A]\nno card\n");
        assert_eq!(cards, [
            Card { name: "Example, Ti 16GB".into(), total_mb: 16_384, free_mb: Some(12_000), celsius: Some(61), watts: Some(143) },
            Card { name: "Other".into(), total_mb: 8_192, ..Card::default() },
        ]);
        let folder = crate::test_support::temp("drm");
        put(&folder.0, "card0/device", &[("mem_info_vram_total", "17179869184"), ("mem_info_vram_used", "1073741824")]);
        put(&folder.0, "card0-DP-1/device", &[("mem_info_vram_total", "17179869184")]);
        assert_eq!(amd_cards(&folder.0), [Card { name: "AMD graphics".into(), total_mb: 16_384, free_mb: Some(15_360), ..Card::default() }]);
    }

    #[test]
    fn what_another_computer_sends_is_cut_to_what_is_possible() {
        let sent = Reading {
            supply: Supply { percent: Some(250), ..Supply::default() }, celsius: Some(9_000), watts: Some(60_000), heat: Heat::Hot,
            cards: vec![Card { name: format!("a\u{7}\n{}", "b".repeat(500)), total_mb: 100, free_mb: Some(900), ..Card::default() }; 40],
        }.bounded();
        assert_eq!((sent.supply.percent, sent.celsius, sent.watts, sent.cards.len()), (Some(100), None, None, MOST_CARDS));
        assert_eq!((sent.cards[0].name.chars().count(), sent.cards[0].free_mb), (NAME, Some(100)));
        assert!(sent.cards[0].name.starts_with("ab"));
    }

    #[test]
    fn this_computer_can_be_read() {
        let here = read();
        assert_eq!(here.clone().bounded(), here, "a real reading is within the bounds");
    }
}
