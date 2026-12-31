SECTIONS {
  .text 0 : { LONG(0x20010000) KEEP(*(.vectors)) *(.text*) *(.rodata*) }
  /DISCARD/ : { *(.ARM.*) *(.data*) *(.bss*) }
}
