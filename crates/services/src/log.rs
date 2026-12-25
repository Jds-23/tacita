use std::io::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn line(service: &str, message: core::fmt::Arguments<'_>) {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let _ = writeln!(std::io::stdout(), "{seconds} {service} {message}");
}

#[macro_export]
macro_rules! log {
    ($service:expr, $($argument:tt)*) => {
        $crate::log::line($service, format_args!($($argument)*))
    };
}
