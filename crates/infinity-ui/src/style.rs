pub trait ClassPart {
    fn write_class(self, out: &mut String);
}

fn push(out: &mut String, raw: &str) {
    let raw = raw.trim();
    if raw.is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str(raw);
}

impl ClassPart for &str {
    fn write_class(self, out: &mut String) {
        push(out, self);
    }
}

impl ClassPart for String {
    fn write_class(self, out: &mut String) {
        push(out, &self);
    }
}

impl ClassPart for &String {
    fn write_class(self, out: &mut String) {
        push(out, self);
    }
}

impl<T: ClassPart> ClassPart for Option<T> {
    fn write_class(self, out: &mut String) {
        if let Some(inner) = self {
            inner.write_class(out);
        }
    }
}

#[macro_export]
macro_rules! cn {
    ($($part:expr),* $(,)?) => {{
        let mut __cn = ::std::string::String::new();
        $( $crate::style::ClassPart::write_class($part, &mut __cn); )*
        __cn
    }};
}

pub const GLASS: &str = "border border-white/10 bg-white/[0.04] backdrop-blur-sm";
pub const GLASS_RAISED: &str =
    "border border-white/10 bg-black/80 backdrop-blur-xl shadow-lg shadow-black/40";
pub const SUNKEN: &str = "border border-white/10 bg-black/20";
pub const HOVER_ACCENT: &str = "hover:border-accent-400/25 hover:bg-accent-500/10 hover:text-white";
pub const FOCUS_RING: &str = "outline-none focus-visible:ring-2 focus-visible:ring-accent-400/40 focus-visible:ring-offset-0";
pub const TRANSITION: &str = "transition duration-150";

pub const EYEBROW: &str = "text-xs uppercase tracking-[0.16em] text-white/42";
pub const OVERLINE: &str = "text-[11px] font-semibold uppercase tracking-[0.18em]";
pub const BODY: &str = "text-[15px] leading-7 text-white/70";
pub const SCROLL_MARGIN: &str = "scroll-mt-[8rem]";

pub fn glass(extra: &str) -> String {
    cn!(GLASS, extra)
}

pub fn sunken(extra: &str) -> String {
    cn!(SUNKEN, extra)
}
