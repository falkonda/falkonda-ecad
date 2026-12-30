//! What `tests/pico.rs` runs, built with `rp2040-hal` 0.11 for `thumbv6m-none-eabi`. It answers letters at its
//! serial port at GPIO0 and GPIO1.
#![no_std]
#![no_main]

use core::cell::RefCell;
use core::fmt::Write;
use core::sync::atomic::{AtomicU32, Ordering};
use critical_section::Mutex;
use embedded_hal::digital::{InputPin, OutputPin};
use embedded_hal::pwm::SetDutyCycle;
use embedded_hal::i2c::I2c as _;
use embedded_hal::spi::SpiBus;
use fugit::{ExtU32, RateExtU32};
use hal::clocks::Clock;
use hal::dma::{single_buffer, DMAExt};
use hal::multicore::{Multicore, Stack};
use hal::pac::{self, interrupt};
use hal::pio::PIOExt;
use hal::timer::Alarm;
use hal::uart::{DataBits, StopBits, UartConfig, UartPeripheral};
use hal::{adc::AdcPin, gpio, pwm, spi, Adc, Sio, Timer, Watchdog, I2C};
use rp2040_hal as hal;

#[link_section = ".boot2"]
#[used]
static BOOT2: [u8; 256] = rp2040_boot2::BOOT_LOADER_W25Q080;

static RINGS: AtomicU32 = AtomicU32::new(0);
static ALARM: Mutex<RefCell<Option<hal::timer::Alarm0>>> = Mutex::new(RefCell::new(None));
static STACK: Stack<1024> = Stack::new();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        cortex_m::asm::bkpt();
    }
}

/// Every millisecond, and GPIO3 changes with it.
#[interrupt]
fn TIMER_IRQ_0() {
    critical_section::with(|cs| {
        if let Some(a) = ALARM.borrow_ref_mut(cs).as_mut() {
            a.clear_interrupt();
            let _ = a.schedule(1.millis());
        }
    });
    unsafe { (*pac::SIO::ptr()).gpio_out_xor().write(|w| w.bits(1 << 3)) };
    RINGS.store(RINGS.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
}

/// The second processor gives back each number with three more, divided by seven.
fn second() {
    let pac = unsafe { pac::Peripherals::steal() };
    let mut sio = Sio::new(pac.SIO);
    loop {
        let n = sio.fifo.read_blocking();
        sio.fifo.write_blocking((n + 3) / 7);
    }
}

#[hal::entry]
fn main() -> ! {
    let mut pac = pac::Peripherals::take().unwrap();
    let mut watchdog = Watchdog::new(pac.WATCHDOG);
    let why = unsafe { (*pac::WATCHDOG::ptr()).reason().read().bits() };
    let clocks = hal::clocks::init_clocks_and_plls(
        12_000_000, pac.XOSC, pac.CLOCKS, pac.PLL_SYS, pac.PLL_USB, &mut pac.RESETS, &mut watchdog,
    )
    .ok()
    .unwrap();
    let mut sio = Sio::new(pac.SIO);
    let pins = gpio::Pins::new(pac.IO_BANK0, pac.PADS_BANK0, sio.gpio_bank0, &mut pac.RESETS);
    let mut timer = Timer::new(pac.TIMER, &mut pac.RESETS, &clocks);
    let uart = UartPeripheral::new(
        pac.UART0, (pins.gpio0.into_function(), pins.gpio1.into_function()), &mut pac.RESETS,
    )
    .enable(UartConfig::new(115_200.Hz(), DataBits::Eight, None, StopBits::One), clocks.peripheral_clock.freq())
    .unwrap();
    let mut uart = uart;
    let _: gpio::Pin<_, gpio::FunctionSioOutput, gpio::PullDown> = pins.gpio3.into_push_pull_output();

    // GPIO2 is a quarter of a millisecond high, every millisecond.
    let slices = pwm::Slices::new(pac.PWM, &mut pac.RESETS);
    let mut wave = slices.pwm1;
    wave.set_div_int(5);
    wave.set_top(24_999);
    wave.enable();
    wave.channel_a.output_to(pins.gpio2);
    wave.channel_a.set_duty_cycle(6_250).unwrap();

    let mut alarm = timer.alarm_0().unwrap();
    alarm.schedule(1.millis()).unwrap();
    alarm.enable_interrupt();
    critical_section::with(|cs| ALARM.borrow_ref_mut(cs).replace(alarm));
    unsafe { pac::NVIC::unmask(pac::Interrupt::TIMER_IRQ_0) };

    let mut multi = Multicore::new(&mut pac.PSM, &mut pac.PPB, &mut sio.fifo);
    multi.cores()[1].spawn(STACK.take().unwrap(), second).unwrap();

    let mut i2c = I2C::new_controller(
        pac.I2C0, pins.gpio4.reconfigure::<gpio::FunctionI2C, gpio::PullUp>(), pins.gpio5.reconfigure::<gpio::FunctionI2C, gpio::PullUp>(), 400.kHz(), &mut pac.RESETS, clocks.system_clock.freq(),
    );
    let spi_pins = (pins.gpio19.into_function(), pins.gpio16.into_function(), pins.gpio18.into_function());
    let mut spi = spi::Spi::<_, _, _, 8>::new(pac.SPI0, spi_pins).init(
        &mut pac.RESETS, clocks.peripheral_clock.freq(), 4.MHz(), embedded_hal::spi::MODE_0,
    );
    let mut adc = Adc::new(pac.ADC, &mut pac.RESETS);
    let mut knob = AdcPin::new(pins.gpio26.into_floating_input()).unwrap();
    let mut warm = adc.take_temp_sensor().unwrap();

    // Two machines: one sends lamps their colours, the other counts how long GPIO7 is high.
    let (mut pio, sm0, sm1, _, _) = pac.PIO0.split(&mut pac.RESETS);
    let lamp: gpio::Pin<_, gpio::FunctionPio0, _> = pins.gpio6.into_function();
    let _: gpio::Pin<_, gpio::FunctionPio0, gpio::PullDown> = pins.gpio7.reconfigure();
    let colours = pio_proc::pio_asm!(
        ".side_set 1", ".wrap_target",
        "bitloop:", "out x, 1 side 0 [2]", "jmp !x zero side 1 [1]", "jmp bitloop side 1 [4]",
        "zero:", "nop side 0 [4]", ".wrap"
    );
    let installed = pio.install(&colours.program).unwrap();
    let (mut sm, _, tx) = hal::pio::PIOBuilder::from_installed_program(installed)
        .buffers(hal::pio::Buffers::OnlyTx)
        .side_set_pin_base(lamp.id().num)
        .out_shift_direction(hal::pio::ShiftDirection::Left)
        .autopull(true)
        .pull_threshold(24)
        .clock_divisor_fixed_point(15, 160)
        .build(sm0);
    sm.set_pindirs([(lamp.id().num, hal::pio::PinDir::Output)]);
    let _sm = sm.start();
    let measure = pio_proc::pio_asm!(
        ".wrap_target", "mov x, !null", "wait 0 pin 0", "wait 1 pin 0",
        "count:", "jmp x-- test", "test:", "jmp pin count", "mov isr, !x", "push", ".wrap"
    );
    let installed = pio.install(&measure.program).unwrap();
    let (sm, mut long, _) = hal::pio::PIOBuilder::from_installed_program(installed)
        .in_pin_base(7)
        .jmp_pin(7)
        .build(sm1);
    let _sm1 = sm.start();

    let dma = pac.DMA.split(&mut pac.RESETS);
    let (mut ch0, mut tx) = (Some(dma.ch0), Some(tx));
    let mut button = pins.gpio9.into_pull_up_input();
    let mut mark = pins.gpio25.into_push_pull_output();
    let _ = write!(uart, "ready {why}\r\n");
    loop {
        let mut byte = [0];
        if uart.read_full_blocking(&mut byte).is_err() {
            continue;
        }
        let now = timer.get_counter().ticks();
        let _ = match byte[0] {
            b't' => {
                cortex_m::asm::delay(125_000);
                let took = timer.get_counter().ticks() - now;
                write!(uart, "{took} {}\r\n", RINGS.load(Ordering::Relaxed))
            }
            b'2' => {
                let n = 1000;
                sio.fifo.write_blocking(n);
                let back = sio.fifo.read_blocking();
                write!(uart, "{back}\r\n")
            }
            b'a' => {
                let (a, b): (u16, u16) = (nb::block!(read(&mut adc, &mut knob)).unwrap(), nb::block!(read(&mut adc, &mut warm)).unwrap());
                write!(uart, "{a} {b}\r\n")
            }
            b'i' => {
                let mut got = [0; 2];
                let good = i2c.write_read(0x5Cu8, &[0x0F], &mut got);
                let bad = i2c.read(0x33u8, &mut [0]);
                write!(uart, "{} {got:?} {}\r\n", good.is_ok(), bad.is_err())
            }
            b's' => {
                let mut words = [0xA5, 0x3C, 0x01];
                spi.transfer_in_place(&mut words).unwrap();
                write!(uart, "{words:?}\r\n")
            }
            b'l' => {
                let words = cortex_m::singleton!(: [u32; 3] = [0x0102FF00, 0xFF00FF00, 0x80000000]);
                if let (Some(c), Some(t), Some(w)) = (ch0.take(), tx.take(), words) {
                    let (c, _, t) = single_buffer::Config::new(c, w, t).start().wait();
                    (ch0, tx) = (Some(c), Some(t));
                }
                write!(uart, "lamps\r\n")
            }
            b'm' => {
                while long.read().is_some() {}
                let n = loop {
                    if let Some(n) = long.read() {
                        break n;
                    }
                };
                write!(uart, "{n}\r\n")
            }
            b'f' => {
                let (a, b) = (hal::rom_data::float_funcs::fsin(1.0), hal::rom_data::double_funcs::ddiv(1.0, 3.0));
                write!(uart, "{a} {b}\r\n")
            }
            b'w' => {
                watchdog.start(20_000.micros());
                write!(uart, "waits\r\n")
            }
            b'z' => {
                // Sleeps between interrupts, for ten of them.
                let from = RINGS.load(Ordering::Relaxed);
                while RINGS.load(Ordering::Relaxed) < from + 10 {
                    cortex_m::asm::wfi();
                }
                write!(uart, "slept {}\r\n", timer.get_counter().ticks() - now)
            }
            b'b' => {
                let _ = mark.set_high();
                while button.is_high().unwrap() {}
                let _ = mark.set_low();
                write!(uart, "pressed\r\n")
            }
            b'F' => {
                // The last 4 KiB of the flash, by the functions that are burnt in.
                let word = 0x101F_F000 as *const u32;
                let before = unsafe { word.read_volatile() };
                let page = [0x5A_u8; 256];
                critical_section::with(|_| unsafe { write_flash(&page) });
                let after = unsafe { word.read_volatile() };
                write!(uart, "{before:x} {after:x}\r\n")
            }
            b'x' => {
                let _ = write!(uart, "breaks\r\n");
                uart.write_full_blocking(b"");
                while unsafe { (*pac::UART0::ptr()).uartfr().read().busy().bit_is_set() } {}
                unsafe { (0x3000_0000 as *mut u32).write_volatile(1) };
                Ok(())
            }
            n => write!(uart, "{}\r\n", n + 1),
        };
    }
}

fn read<P>(adc: &mut Adc, pin: &mut P) -> nb::Result<u16, hal::adc::InvalidPinError>
where
    Adc: embedded_hal_0_2::adc::OneShot<Adc, u16, P>,
    P: embedded_hal_0_2::adc::Channel<Adc>,
{
    embedded_hal_0_2::adc::OneShot::read(adc, pin).map_err(|_| nb::Error::WouldBlock)
}

#[link_section = ".data.write_flash"]
#[inline(never)]
unsafe fn write_flash(page: &[u8; 256]) {
    use hal::rom_data as rom;
    let mut again = [0u32; 64];
    for (k, w) in again.iter_mut().enumerate() {
        *w = ((0x1000_0000 + 4 * k) as *const u32).read_volatile();
    }
    let (connect, exit, erase, program, flush) = (
        rom::connect_internal_flash::ptr(), rom::flash_exit_xip::ptr(), rom::flash_range_erase::ptr(),
        rom::flash_range_program::ptr(), rom::flash_flush_cache::ptr(),
    );
    connect();
    exit();
    erase(0x1F_F000, 4096, 65536, 0xD8);
    program(0x1F_F000, page.as_ptr(), 256);
    flush();
    let begin: extern "C" fn() = core::mem::transmute((again.as_ptr() as usize | 1) as *const ());
    begin();
}
