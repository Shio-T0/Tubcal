use crate::runtime::{env::Ctx, store::Ptr};

pub fn abort(ctx: &mut impl Ctx) {
	ctx.host().log("error: abort called");
}

pub fn print(ctx: &mut impl Ctx, ptr: Ptr, len: u32) {
	match ctx.read_string(ptr, len) {
		Ok(s) => ctx.host().log(&s),
		Err(_) => ctx.host().log("error: failed to read string for printing"),
	}
}

pub fn sleep(ctx: &mut impl Ctx, seconds: i32) {
	let host = ctx.host();
	let duration = std::time::Duration::from_secs(seconds.max(0) as u64).min(host.limits.sleep_max);
	crate::runtime::stop::sleep(duration);
}

/// What a source has so far, for a page that fills in as it goes. Read waits for the whole answer.
pub fn send_partial_result(_ctx: &mut impl Ctx, _value: i32) {}
