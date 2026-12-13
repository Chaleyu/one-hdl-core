use std::{collections::BTreeMap, sync::LazyLock};

pub struct Entry {
    pub xdc: bool,
    pub flags: Vec<&'static str>,
}

pub static COMMANDS: LazyLock<BTreeMap<&'static str, Entry>> = LazyLock::new(|| {
    // The VS Code snapshot omits synth_design, which is also highlighted by Zed.
    include_str!("../data/commands.txt")
        .lines()
        .chain(["synth_design tcl -top -part -mode -flatten_hierarchy -directive -quiet -verbose"])
        .map(|row| {
            let mut fields = row.split_ascii_whitespace();
            let command = fields.next().unwrap();
            (
                command,
                Entry {
                    xdc: fields.next() == Some("xdc"),
                    flags: fields.collect(),
                },
            )
        })
        .collect()
});

pub const PROPERTIES: &[&str] = &[
    "PACKAGE_PIN",
    "IOSTANDARD",
    "DRIVE",
    "SLEW",
    "IN_TERM",
    "OUT_TERM",
    "ASYNC_REG",
    "MARK_DEBUG",
    "KEEP",
    "KEEP_HIERARCHY",
    "DONT_TOUCH",
    "CLOCK_DEDICATED_ROUTE",
    "CONFIG_MODE",
    "BITSTREAM.CONFIG.SPI_BUSWIDTH",
    "LOC",
    "BEL",
    "IS_LOC_FIXED",
];
