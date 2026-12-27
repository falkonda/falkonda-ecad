//! Tells what a net carries from the names of the net and of the pins on it.

use crate::words::Words;
use crate::{Bus, MemoryKind};

/// What is known of a net besides its own name.
#[derive(Clone, Default, Debug)]
pub struct Pins {
    /// The names of the pins of chips on it.
    pub chips: Vec<Words>,
    /// The names of the pins of connectors on it.
    pub sockets: Vec<Words>,
    /// Libraries, names and values of the connectors.
    pub socket_parts: Vec<Words>,
    /// The same for the chips.
    pub chip_parts: Vec<Words>,
}

/// Of sound: no line of it is quick, unless it is a clock.
const SOUND: [&str; 24] = [
    "EAR", "EARP", "EARN", "EARPIECE", "SPK", "SPKP", "SPKN", "SPKR", "SPEAKER", "LOUDSPEAKER", "HEADPHONE",
    "HPL", "HPR", "MIC", "MICP", "MICN", "MICBIAS", "AUDIO", "AOUT", "LINEOUT", "LINEIN", "BUZZER", "BUZZ", "BEEP",
];

/// Of a pair of nets. `base` is the name without its sign.
pub fn pair_bus(own: &Words, pins: &Pins) -> Option<Bus> {
    let by_name = named_pair(own);
    if by_name.is_some() {
        return by_name;
    }
    let at = |part: &[&str]| pins.socket_parts.iter().any(|p| p.mentions(part));
    let on_data_pin = pins.chips.iter().any(is_data);
    if is_data(own) || (on_data_pin && own.whole.trim_end_matches(['+', '-']).ends_with('D')) {
        return Some(Bus::Usb2);
    }
    if at(&["USB"]) && pins.sockets.iter().any(is_data) {
        return Some(Bus::Usb2);
    }
    if at(&["RJ45", "RJ-45", "8P8C", "MAGJACK"])
        && pins.sockets.iter().any(|w| w.any(&["TD", "RD", "TX", "RX", "TRD", "TRP"]))
    {
        return Some(Bus::Ethernet);
    }
    let named = pins.chips.iter().chain(&pins.sockets).find_map(named_pair);
    named.or_else(|| {
        pins.socket_parts.iter().find_map(|p| {
            let of = |words: &[&str], bus| p.mentions(words).then_some(bus);
            of(&["HDMI"], Bus::Hdmi)
                .or(of(&["DISPLAYPORT"], Bus::DisplayPort))
                .or(of(&["SATA"], Bus::Sata))
                .or(of(&["SFP"], Bus::Serial))
        })
    })
}

/// `D+` and `U1D+` are USB if something says so, or if there is nothing but a D.
fn is_data(w: &Words) -> bool {
    w.any(&["D", "DP", "DM", "D+", "DN"])
        && w.iter().all(|w| w.trim_matches(|c: char| c.is_ascii_digit()).len() <= 2)
}

/// What the name of a pin says of the pair that it belongs to.
pub fn pin_pair(w: &Words) -> Option<Bus> {
    named_pair(w).or_else(|| is_data(w).then_some(Bus::Usb2))
}

fn named_pair(w: &Words) -> Option<Bus> {
    let usb = w.mentions(&["USB"]);
    let is_link = w.any(&["TX", "RX", "TXP", "TXN", "RXP", "RXN", "TXD", "RXD", "ML", "LANE"]);
    let is_data = w.any(&["D", "DP", "DM", "DN", "DATA"]);
    Some(
        if w.any(&[
            "AUX", "AUXP", "AUXN", "SBU", "CC", "VBUS", "SENSE", "SNS", "ISNS", "CS", "IN", "AIN",
            // Of a programmer, which has no pairs.
            "SWCLK", "SWDCLK", "TCK",
        ]) {
            return None;
        } else if w
            .mentions(&["CANH", "CANL", "CAN_H", "CAN_L", "RS485", "RS422", "RS-485", "RS232"])
        {
            Bus::Slow
        } else if w.mentions(&["SSTX", "SSRX", "USBSS", "USB_SS", "SUPERSPEED"])
            || (usb && is_link && !is_data)
        {
            Bus::Usb3
        } else if w.mentions(&["HDMI", "TMDS"]) {
            Bus::Hdmi
        } else if w.any(&["PET", "PER", "PETP", "PETN", "PERP", "PERN", "PETX", "PERX"])
            || w.mentions(&["PCIE", "PCI_E", "PCI-E", "PEX_"])
        {
            if w.is_clock() { Bus::ClockPair } else { Bus::Pcie }
        } else if w.mentions(&["SATA"]) {
            Bus::Sata
        } else if w.mentions(&["DPHY", "MIPI"]) || w.any(&["CSI", "DSI"]) {
            Bus::Mipi
        } else if w.mentions(&["DISPLAYPORT"]) || w.any(&["EDP"]) || (w.any(&["DP"]) && is_link) {
            Bus::DisplayPort
        } else if w.any(&["DQS", "DQSP", "DQSN"]) || (w.is_ddr() && w.is_clock()) {
            Bus::Memory(MemoryKind::in_name(&w.whole).unwrap_or(MemoryKind::Unknown))
        } else if usb {
            Bus::Usb2
        } else if w.is_clock() || w.mentions(&["REFCLK"]) {
            Bus::ClockPair
        } else if w.any(&[
            "SGMII", "SFP", "SFI", "XFI", "QSFP", "XAUI", "RXAUI", "SERDES", "GTX", "GTH", "GTY",
            "GTP", "MGT", "JESD", "CPRI",
        ]) {
            Bus::Serial
        } else if w.any(&[
            "TRD", "TRP", "TRN", "TRDP", "TRDN", "MDI", "ETH", "LAN", "TPTX", "TPRX", "TPI", "TPO",
        ]) || w.mentions(&["ETHERNET"])
        {
            Bus::Ethernet
        } else if w.mentions(&["LVDS", "FPDLINK", "GMSL"]) {
            Bus::Lvds
        } else if w.any(&SOUND) {
            Bus::Slow
        } else {
            return None;
        },
    )
}

/// Slow by what they are for, however quick the driver may be.
const SLOW: [&str; 62] = [
    "SCL", "SDA", "I2C", "SMB", "SMBUS", "SMBCLK", "SMBDAT", "CEC", "HPD", "HOTPLUG", "RST",
    "RSTN", "RESET", "NRST", "PERST", "EN", "ENABLE", "OE", "INT", "IRQ", "ALERT", "LED", "PWM",
    "CC", "TACH", "TACHO", "SEL", "MODE", "BOOT", "WAKE", "PEWAKE", "CLKREQ", "DET", "DETECT",
    "PG", "PGOOD", "FAULT", "FLT", "SWDIO", "SWCLK", "SWDCLK", "SWO", "TCK", "TMS", "TDI", "TDO",
    "TRST", "SENSE", "SNS", "ADC", "AIN", "AN", "UART", "RTS", "CTS", "SUSCLK", "BTN", "BUTTON",
    "ID", "BAT", "GPIO", "CTRL",
];

/// Of a net that is no part of a pair.
pub fn single_bus(own: &Words, pins: &Pins) -> Option<Bus> {
    let is_socket = |part: &[&str]| pins.socket_parts.iter().any(|p| p.mentions(part));
    let memory = pins.chip_parts.iter().find_map(memory_part);
    if let Some(bus) = named(own, memory) {
        return Some(bus);
    }
    let on_card =
        is_socket(&["MICROSD", "MICRO_SD", "SD_CARD", "SDCARD", "TF-CARD", "TF_CARD", "TF-01"]);
    if on_card && pins.sockets.iter().any(|w| w.any(&["CLK", "CMD", "DAT", "DATA"])) {
        return Some(Bus::SdCard);
    }
    let is_antenna =
        is_socket(&["ANTENNA", "U.FL", "UFL", "IPEX", "MHF", "_SMA", "SMA_", "COAXIAL"])
            && !is_socket(&["BNC", "RCA", "NFC"]);
    let mut named_pins = pins.chips.iter().chain(&pins.sockets);
    let is_plain = pins.chip_parts.iter().any(is_plain_radio);
    let radio = pins.chips.iter().any(|w| is_radio_pin(w, is_plain));
    let is_coil = pins.chip_parts.iter().chain(&pins.socket_parts).any(|p| p.mentions(&COILS));
    let is_called = own.any(&["ANT", "ANTENNA"]) && !own.any(&["DET", "DETECT", "PWR", "BIAS", "SW", "NC", "SHORT"]);
    if !is_coil && (radio || is_called || (is_antenna && is_radio_name(own))) {
        return Some(Bus::Radio);
    }
    named_pins.find_map(|w| named(w, memory))
}

/// Chips for cards and tags. Their antennas are coils, far smaller than the wave.
const COILS: [&str; 9] = ["NFC", "RFID", "PN532", "PN512", "PN71", "RC522", "RC663", "ST25", "TRF79"];

fn is_radio_name(w: &Words) -> bool {
    w.any(&[
        "ANT", "ANTENNA", "RF", "RFIN", "RFOUT", "RFIO", "LNA", "GPS", "GNSS", "LORA", "WIFI",
        "BLE",
    ])
}

/// Pins of the ports that a PIC has, `RA0` to `RG9`.
pub fn is_port(word: &str) -> bool {
    let number = word.strip_prefix('R').and_then(|w| w.strip_prefix(['A', 'B', 'C', 'D', 'E', 'F', 'G']));
    number.is_some_and(|n| !n.is_empty() && n.len() < 3 && n.bytes().all(|b| b.is_ascii_digit()))
}

/// `is_radio`: whether the chip is one of those that call their pins only `TX` and `RXP`.
fn is_radio_pin(w: &Words, is_radio: bool) -> bool {
    const PINS: [&str; 20] = [
        "ANT", "ANTENNA", "ANTP", "ANTN", "RF", "RFP", "RFN", "RFIO", "RFIOP", "RFION", "RFIN", "RFIP", "RFOUT",
        "RFI", "RFO", "RFC", "LNA", "LNAIN", "SUBG", "PAO",
    ];
    const ABOUT: [&str; 34] = [
        "EN", "SW", "SEL", "CTRL", "VDD", "VCC", "GND", "VSS", "AVDD", "DVDD", "VR", "NC", "ON", "OFF", "KILL",
        "LDO", "NFC", "CTX", "CRX", "DET", "DETECT", "SHORT", "USE", "SYNC", "MOD", "BYPASS", "DECOUPL", "ACTIVE",
        "BIAS", "PWR", "LED", "FEM", "VBAT", "TXD",
    ];
    let is_named = w.any(&PINS) || w.mentions(&["PA_OUT", "PAOUT", "PA_BOOST"]);
    let is_named = is_named || (is_radio && w.any(&["TX", "TXP", "TXM", "RXP", "RXN"]));
    is_named && !w.any(&ABOUT) && !w.mentions(&["GPIO", "VDD", "VCC", "GND", "VSS"])
}

/// Radios with pins that are only called `TX` or `RXP`.
fn is_plain_radio(w: &Words) -> bool {
    w.iter().any(|w| ["SI40", "SI43", "SI44", "SI46", "RFM2", "RFM4", "MRF89"].iter().any(|r| w.starts_with(r)))
}


/// Memories whose pins have no names that would tell, by how the names of the chips start.
const MEMORIES: [(&str, MemoryKind); 24] = [
    ("MT46", MemoryKind::Ddr1),
    ("MT47", MemoryKind::Ddr2),
    ("K4T", MemoryKind::Ddr2),
    ("IS43DR", MemoryKind::Ddr2),
    ("MT41", MemoryKind::Ddr3),
    ("K4B", MemoryKind::Ddr3),
    ("H5TQ", MemoryKind::Ddr3),
    ("H5TC", MemoryKind::Ddr3),
    ("IS43TR", MemoryKind::Ddr3),
    ("W631G", MemoryKind::Ddr3),
    ("W632G", MemoryKind::Ddr3),
    ("NT5C", MemoryKind::Ddr3),
    ("MT40", MemoryKind::Ddr4),
    ("K4A", MemoryKind::Ddr4),
    ("H5AN", MemoryKind::Ddr4),
    ("IS43QR", MemoryKind::Ddr4),
    ("NT5AD", MemoryKind::Ddr4),
    ("MT60", MemoryKind::Ddr5),
    ("MT52", MemoryKind::Lpddr3),
    ("MT53", MemoryKind::Lpddr4),
    ("K4F", MemoryKind::Lpddr4),
    ("K4U", MemoryKind::Lpddr4),
    ("IS43LQ", MemoryKind::Lpddr4),
    ("MT62", MemoryKind::Lpddr5),
];

/// The kind of a memory chip by how makers call it.
pub fn memory_chip(w: &Words) -> Option<MemoryKind> {
    MEMORIES.iter().find(|(start, _)| w.iter().any(|w| w.starts_with(start))).map(|m| m.1)
}

/// The kind of a memory chip by its name or that of its library.
fn memory_part(w: &Words) -> Option<MemoryKind> {
    let by_start = memory_chip(w);
    let is_some = || w.is_ddr().then_some(MemoryKind::Unknown);
    by_start.or_else(|| MemoryKind::in_name(&w.whole)).or_else(is_some)
}

fn named(w: &Words, memory: Option<MemoryKind>) -> Option<Bus> {
    let data = w.any(&["D", "DQ", "DATA", "DAT", "IO", "SIO", "SD"]);
    let spi = w.any(&[
        "SPI", "MISO", "MOSI", "SCK", "SCLK", "SDI", "SDO", "CIPO", "COPI", "HSPI", "VSPI", "FSPI",
    ]);
    let clock = w.is_clock();
    Some(if w.is_empty() {
        return None;
    } else if w.any(&SLOW) && !w.any(&["QSPI", "SDIO", "RGMII"]) {
        Bus::Slow
    } else if w.is_ddr()
        || (memory.is_some()
            && (clock || w.any(&["DQ", "DM", "DQM", "BA", "RAS", "CAS", "WE", "CKE", "ODT", "A"])))
    {
        if w.any(&["VREF", "ZQ", "RSTN", "ALERTN"]) {
            Bus::Slow
        } else {
            Bus::Memory(MemoryKind::in_name(&w.whole).or(memory).unwrap_or(MemoryKind::Unknown))
        }
    } else if w.any(&["RGMII", "GMII", "RMII", "MII"]) && !w.any(&["MDC", "MDIO"]) {
        Bus::Rgmii
    } else if w.any(&["MDC", "MDIO"]) {
        Bus::Slow
    } else if w.any(&["SDIO", "SDMMC", "EMMC", "MMC"])
        || (w.any(&["SD"]) && (clock || w.any(&["CMD", "DAT", "DATA"])))
    {
        Bus::SdCard
    } else if w.any(&["QSPI", "OSPI", "SPIFI", "XSPI"]) || (w.any(&["FLASH"]) && (clock || data)) {
        if w.any(&["CS", "SS", "CSN", "NCS", "WP", "HOLD"]) { Bus::Slow } else { Bus::Qspi }
    } else if spi {
        if w.any(&["CS", "SS", "CSN", "NCS"]) { Bus::Slow } else { Bus::Spi }
    } else if w.any(&[
        "TX", "RX", "TXD", "RXD", "UTXD", "URXD", "MIDI", "DMX", "LIN", "CAN", "CANTX", "CANRX",
    ]) {
        Bus::Slow
    } else if clock {
        if w.any(&["RTC", "LR", "SLOW", "32K", "LF"]) { Bus::Slow } else { Bus::Clock }
    } else if w.any(&SOUND) {
        Bus::Slow
    } else {
        return None;
    })
}

/// Chips whose USB runs at 12 Mbit/s and no faster, by how their names start.
const FULL_SPEED: [&str; 62] = [
    "RP2040", "RP2350", "RP2354", "STM32F0", "STM32F1", "STM32F3", "STM32F40", "STM32F41",
    "STM32L", "STM32G", "STM32C0", "STM32U0", "STM32U3", "STM32WB", "STM32H5", "GD32F1", "GD32F3",
    "AT32F4", "ATSAMD", "SAMD2", "SAMD5", "ATMEGA", "ATXMEGA", "AT90USB", "PIC16", "PIC18",
    "PIC24", "PIC32MX", "PIC32MM", "NRF52", "NRF53", "ESP32-S2", "ESP32-S3", "ESP32S3", "ESP32-C3",
    "ESP32-C6", "ESP32-H2", "CH340", "CH341", "CH343", "CH9102", "CH552", "CH554", "CH559",
    "CH32V1", "CH32V2", "CP210", "CP2102", "FT230", "FT231", "FT232R", "FT234", "FT2232D",
    "PL2303", "MCP2221", "MCP2200", "MCP2210", "EFM8", "EFM32", "LPC11U", "MKL2", "TUSB3410",
];

/// Whether a chip's USB is slow by the chip's name.
pub fn is_full_speed(value: &str, footprint: &str) -> bool {
    let (value, footprint) = (value.to_uppercase(), footprint.to_uppercase());
    let name = footprint.split_once(':').map_or(&*footprint, |f| f.1);
    FULL_SPEED.iter().any(|c| value.contains(c) || name.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_pairs_by_name() {
        for (name, bus) in [
            ("/CM5/USB3-0-RX_N", Some(Bus::Usb3)),
            ("/CM5/USB3-1-D_N", Some(Bus::Usb2)),
            ("/CM5/USB2P.D_P", Some(Bus::Usb2)),
            ("/SoM/USBSS0.RX+", Some(Bus::Usb3)),
            ("/CM5/HDMI_PI.CK_P", Some(Bus::Hdmi)),
            ("/CM5/PCIE_PI.TX_N", Some(Bus::Pcie)),
            ("/M.2/PCIe_{C1x4}.CLK+", Some(Bus::ClockPair)),
            ("/M.2/M2_E_PET0_N", Some(Bus::Pcie)),
            ("/CM5/DPHY0_P.D0_N", Some(Bus::Mipi)),
            ("/CSI/CAM0.CSI0_D1+", Some(Bus::Mipi)),
            ("/CM5/ETH_PI.TRD0_P", Some(Bus::Ethernet)),
            ("/DP0.TX1_C-", Some(Bus::DisplayPort)),
            ("/DP0.AUX+", None),
            ("/SFP/SFI.RX+", Some(Bus::Serial)),
            ("/SFI_REFCLK+", Some(Bus::ClockPair)),
            ("/DDR4-PS.DQS_P0", Some(Bus::Memory(MemoryKind::Ddr4))),
            ("/LVDS_TURNCLK1_N", Some(Bus::ClockPair)),
            ("/D+", Some(Bus::Usb2)),
            ("usb_d-", Some(Bus::Usb2)),
            ("/RS485_DATA1_P", Some(Bus::Slow)),
            ("/Battery/SRP", None),
            ("/OUT+", None),
            ("/EAR+", Some(Bus::Slow)),
            ("/SPK_CLK+", Some(Bus::ClockPair)),
            ("PA01_SWCLK", None),
        ] {
            assert_eq!(pair_bus(&Words::of_net(name), &Pins::default()), bus, "{name}");
        }
    }

    #[test]
    fn knows_lines_by_name() {
        for (name, bus) in [
            ("/CM5/SD_CLK", Some(Bus::SdCard)),
            ("/CM5/SD_PWR_ON", None),
            ("/RP2040/QSPI_SD0", Some(Bus::Qspi)),
            ("/IO/SCL", Some(Bus::Slow)),
            ("/nRF54L15/D2_FLASH", Some(Bus::Qspi)),
            ("RP_proj_clk", Some(Bus::Clock)),
            ("/DDR4-PS.DQ5", Some(Bus::Memory(MemoryKind::Ddr4))),
            ("/DDR4-PS.A13", Some(Bus::Memory(MemoryKind::Ddr4))),
            ("/CM5/PWR_BUT", None),
            ("/CM5/GPIO16", Some(Bus::Slow)),
            ("/UART.RX", Some(Bus::Slow)),
            ("/SPI.SCK", Some(Bus::Spi)),
            ("Net-(U1-DP)", None),
            ("/M.2/SUSCLK", Some(Bus::Slow)),
            ("/SWCLK", Some(Bus::Slow)),
            ("/SPEAKER", Some(Bus::Slow)),
            ("/ANT", Some(Bus::Radio)),
            ("/ANT_SEL", Some(Bus::Slow)),
            ("/ANT_DET", Some(Bus::Slow)),
            ("/MIC_CLK", Some(Bus::Clock)),
        ] {
            assert_eq!(single_bus(&Words::of_net(name), &Pins::default()), bus, "{name}");
        }
    }
    #[test]
    fn knows_pins_of_radios() {
        let is = |name: &str| is_radio_pin(&Words::of(name), false);
        for name in [
            "ANT", "RF_P", "RFP", "RFIOP", "LNA_IN", "SUBG_O0", "PA_BOOST", "RFO_HP", "RFI_N", "ANT1", "RF2G4_IO1", "RF_OUT",
            "PAO_M", "2.4G_Ant",
        ] {
            assert!(is(name), "{name}");
        }
        for name in [
            "VR_PA", "LNA_EN", "ANT_SEL", "RF_GND", "VDDRF", "VBAT_RF", "ANTSEL", "BOOST", "ANT_DETECT", "PA_EN", "PA_IN", "PA3",
            "RADIOLED", "TX", "VSSRF",
        ] {
            assert!(!is(name), "{name}");
        }
        assert!(is_radio_pin(&Words::of("RXp"), true));
        assert!(is_port("RF3") && is_port("RB12") && !is_port("RFO") && !is_port("RF") && !is_port("RX1"));
        assert!(!is_radio_pin(&Words::of("SEG21/RF3").without(is_port), false));
    }
}
