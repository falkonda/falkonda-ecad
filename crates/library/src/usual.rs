//! What a beginner means by a plain word: "button" is a push button, not an encoder that can be
//! pressed, and "esp32" is a module that can be soldered. These come first, the search follows.

use std::collections::HashMap;
use std::sync::OnceLock;

/// What is typed, without anything between letters and digits, and the parts to show first.
pub const USUAL: &[(&[&str], &[&str])] = &[
    (&["res", "resistors"], &["Device:R"]),
    (&["cap", "caps", "capacitors", "ceramiccapacitor"], &["Device:C", "Device:C_Polarized"]),
    (&["leds", "redled", "greenled", "blueled", "whiteled", "yellowled"], &["Device:LED"]),
    (&["transistor", "transistors"], &["Device:Q_NPN", "Device:Q_PNP", "Device:Q_NMOS"]),
    (&["nmosfet", "nchannelmosfet"], &["Device:Q_NMOS"]),
    (&["pmosfet", "pchannelmosfet"], &["Device:Q_PMOS"]),
    (
        &["button", "buttons", "pushbutton", "tactilebutton", "tactswitch", "resetbutton"],
        &["Switch:SW_Push"],
    ),
    (&["switch", "switches"], &["Switch:SW_SPST", "Switch:SW_Push", "Switch:SW_SPDT"]),
    (&["slideswitch", "toggleswitch", "powerswitch", "onoffswitch"], &["Switch:SW_SPDT"]),
    (
        &["usb", "usbc", "typec", "usbtypec", "usbcconnector", "usbconnector", "usbport"],
        &["Connector:USB_C_Receptacle_USB2.0_16P"],
    ),
    (
        &["esp32", "wifi", "wifimodule", "bluetooth", "bluetoothmodule"],
        &["RF_Module:ESP32-WROOM-32E", "RF_Module:ESP32-S3-WROOM-1", "RF_Module:ESP32-C3-WROOM-02"],
    ),
    (&["esp32s3"], &["RF_Module:ESP32-S3-WROOM-1"]),
    (&["esp8266"], &["RF_Module:ESP-12F"]),
    (&["arduino", "arduinouno"], &["MCU_Module:Arduino_UNO_R3", "MCU_Module:Arduino_Nano_v3.x"]),
    (&["arduinonano"], &["MCU_Module:Arduino_Nano_v3.x"]),
    (&["pico", "raspberrypico", "raspberrypipico"], &["MCU_Module:RaspberryPi_Pico"]),
    (&["stm32", "bluepill"], &["MCU_ST_STM32F1:STM32F103C8Tx"]),
    (&["atmega328", "atmega"], &["MCU_Microchip_ATmega:ATmega328P-A"]),
    (
        &["ldo", "33vregulator", "regulator33v", "5vto33v"],
        &["Regulator_Linear:AMS1117-3.3"],
    ),
    (
        &["regulator", "voltageregulator"],
        &["Regulator_Linear:AMS1117-3.3", "Regulator_Linear:L7805"],
    ),
    (
        &["buck", "buckconverter", "stepdown", "stepdownconverter"],
        &["Regulator_Switching:TPS54302", "Regulator_Switching:LM2596S-5"],
    ),
    (
        &["charger", "lipocharger", "batterycharger", "liioncharger"],
        &["Battery_Management:MCP73831-2-OT", "Battery_Management:TP4056-42-ESOP8"],
    ),
    (&["opamp", "opamps"], &["Amplifier_Operational:LM358"]),
    (&["timer", "555", "555timer", "timer555"], &["Timer:NE555P", "Timer:NE555D"]),
    (
        &["motordriver", "hbridge"],
        &["Driver_Motor:DRV8833PW", "Driver_Motor:TB6612FNG", "Driver_Motor:L293D"],
    ),
    (&["relay"], &["Relay:Relay_SPDT"]),
    (
        &["temperaturesensor", "tempsensor", "temperature"],
        &["Sensor_Temperature:DS18B20", "Sensor_Temperature:LM35-LP"],
    ),
    (&["hallsensor", "halleffectsensor"], &["Sensor_Magnetic:A1101xUA"]),
    (&["lcd", "lcddisplay"], &["Display_Character:HY1602E"]),
    (
        &["header", "headers", "pinheader", "connector", "connectors", "pins"],
        &[
            "Connector_Generic:Conn_01x04",
            "Connector_Generic:Conn_01x02",
            "Connector_Generic:Conn_01x06",
        ],
    ),
    (
        &["2pinconnector", "2pinheader", "jst", "jstconnector", "batteryconnector"],
        &["Connector_Generic:Conn_01x02"],
    ),
    (&["3pinconnector", "3pinheader"], &["Connector_Generic:Conn_01x03"]),
    (&["4pinconnector", "4pinheader"], &["Connector_Generic:Conn_01x04"]),
    (
        &["screwterminal", "terminalblock", "terminal", "powerconnector"],
        &["Connector:Screw_Terminal_01x02", "Connector:Screw_Terminal_01x03"],
    ),
    (&["dcjack", "powerjack"], &["Connector:Barrel_Jack"]),
    (&["sdcard", "microsd", "microsdcard"], &["Connector:Micro_SD_Card"]),
    (
        &["16mhzcrystal", "crystal16mhz", "8mhzcrystal", "crystal8mhz"],
        &["Device:Crystal", "Device:Crystal_GND24"],
    ),
    (&["shiftregister"], &["74xx:74HC595", "74xx:74HC165"]),
    (
        &["levelshifter", "levelconverter", "logiclevelconverter"],
        &["Logic_LevelTranslator:TXS0108EPW", "Logic_LevelTranslator:TXS0102DCU"],
    ),
    (&["eeprom"], &["Memory_EEPROM:24LC256"]),
    (&["flash", "flashmemory"], &["Memory_Flash:W25Q128JVS"]),
    (&["ethernet"], &["Interface_Ethernet:W5500", "Connector:RJ45"]),
    (&["lora", "loramodule"], &["RF_Module:RFM95W-868S2", "RF_Module:RFM95W-915S2"]),
    (&["gps", "gpsmodule"], &["RF_GPS:NEO-M8N"]),
    (&["rs485"], &["Interface_UART:MAX485E"]),
    (&["can", "cantransceiver"], &["Interface_CAN_LIN:SN65HVD230"]),
    (&["ground"], &["power:GND"]),
    (&["jumper"], &["Jumper:Jumper_2_Open", "Jumper:SolderJumper_2_Open"]),
];

/// The parts to show first for what was typed, if it is a plain word.
pub fn usual(typed: &str) -> &'static [&'static str] {
    static ALL: OnceLock<HashMap<&'static str, &'static [&'static str]>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        USUAL.iter().flat_map(|(words, parts)| words.iter().map(|w| (*w, *parts))).collect()
    });
    all.get(typed).copied().unwrap_or_default()
}
