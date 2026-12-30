//! context_* and webview_* are implemented with Boa (page modeling: see crate::webview). There is
//! no browser behind it: webview_load, webview_get_cookies, webview_delete_cookie and
//! webview_set_rule_list are explicitly unsupported. They return the ABI's -1 family of error codes
//! (JsError has no dedicated unsupported code, and upstream aidoku-rs also returns -1 for these
//! functions) and name the function and reason in the source log.
use crate::{
	js_engine::JsEngine,
	runtime::{
		env::Ctx,
		store::{FFIResult, Ptr, Rid, StoreItem},
	},
	webview::WebView,
};

// Variant names follow the ABI's JsError; naming is not this repo's call
#[allow(clippy::enum_variant_names)]
enum Result {
	Success,
	MissingResult,
	InvalidContext,
	InvalidString,
	InvalidHandler,
}

impl From<Result> for i32 {
	fn from(result: Result) -> i32 {
		match result {
			Result::Success => 0,
			Result::MissingResult => -1,
			Result::InvalidContext => -2,
			Result::InvalidString => -3,
			Result::InvalidHandler => -4,
		}
	}
}

pub fn context_create(ctx: &mut impl Ctx) -> Rid {
	let limits = &ctx.host().limits;
	let engine = JsEngine::new(limits.js_timeout, limits.js_loop_max);
	ctx.host().store.store(StoreItem::JsContext(Box::new(engine)))
}

pub fn context_eval(ctx: &mut impl Ctx, rid: Rid, string_ptr: Ptr, len: u32) -> FFIResult {
	let Ok(source) = ctx.read_string(string_ptr, len) else {
		return Result::InvalidString.into();
	};
	let Some(engine) = ctx.host().store.get_mut(rid).and_then(StoreItem::as_js_context) else {
		return Result::InvalidContext.into();
	};
	match engine.eval(&source) {
		Ok(value) => ctx.host().store.store(StoreItem::String(value)),
		Err(msg) => fail(ctx, msg),
	}
}

pub fn context_eval_async(
	ctx: &mut impl Ctx,
	rid: Rid,
	string_ptr: Ptr,
	len: u32,
) -> FFIResult {
	let Ok(source) = ctx.read_string(string_ptr, len) else {
		return Result::InvalidString.into();
	};
	let Some(engine) = ctx.host().store.get_mut(rid).and_then(StoreItem::as_js_context) else {
		return Result::InvalidContext.into();
	};
	match engine.eval_async(&source) {
		Ok(value) => ctx.host().store.store(StoreItem::String(value)),
		Err(msg) => fail(ctx, msg),
	}
}

pub fn context_get(ctx: &mut impl Ctx, rid: Rid, string_ptr: Ptr, len: u32) -> FFIResult {
	let Ok(name) = ctx.read_string(string_ptr, len) else {
		return Result::InvalidString.into();
	};
	let Some(engine) = ctx.host().store.get_mut(rid).and_then(StoreItem::as_js_context) else {
		return Result::InvalidContext.into();
	};
	match engine.get(&name) {
		Ok(value) => ctx.host().store.store(StoreItem::String(value)),
		Err(msg) => fail(ctx, msg),
	}
}

// The ABI has no error codes distinguishing failure causes, so everything is -1; details
// go to the source log (aligned with AidokuRunner's exceptionHandler printing), truncated
// so a source cannot flood the log with an overlong rejection value
fn fail(ctx: &mut impl Ctx, msg: String) -> FFIResult {
	let truncated: String = msg.chars().take(200).collect();
	ctx.host().log(&format!("js failed: {truncated}"));
	Result::MissingResult.into()
}

pub fn webview_create(ctx: &mut impl Ctx) -> Rid {
	let limits = &ctx.host().limits;
	let Some(view) = WebView::new(limits.js_timeout, limits.js_loop_max) else {
		return Result::MissingResult.into();
	};
	ctx.host().store.store(StoreItem::WebView(Box::new(view)))
}

pub fn webview_set_rule_list(
	ctx: &mut impl Ctx,
	webview: Rid,
	_string_ptr: Ptr,
	_len: u32,
) -> FFIResult {
	unsupported(ctx, webview, "webview_set_rule_list", "content blocking only applies to real page loads")
}

pub fn webview_load(ctx: &mut impl Ctx, webview: Rid, _request: Rid) -> FFIResult {
	unsupported(ctx, webview, "webview_load", "there is no real page to open")
}

pub fn webview_load_html(
	ctx: &mut impl Ctx,
	webview: Rid,
	string_ptr: Ptr,
	len: u32,
	url_ptr: Ptr,
	url_len: u32,
) -> FFIResult {
	let Ok(html) = ctx.read_string(string_ptr, len) else {
		return Result::InvalidString.into();
	};
	let base_url = if url_len > 0 {
		let Ok(url) = ctx.read_string(url_ptr, url_len) else {
			return Result::InvalidString.into();
		};
		Some(url)
	} else {
		None
	};
	let Some(view) = ctx.host().store.get_mut(webview).and_then(StoreItem::as_webview) else {
		return Result::InvalidHandler.into();
	};
	let logs = view.load_html(&html, base_url.as_deref());
	for line in logs {
		ctx.host().log(&line);
	}
	Result::Success.into()
}

pub fn webview_wait_for_load(ctx: &mut impl Ctx, webview: Rid) -> FFIResult {
	// In the sandbox load_html completes synchronously; there is no async load to wait for
	if ctx.host().store.get_mut(webview).and_then(StoreItem::as_webview).is_none() {
		return Result::InvalidHandler.into();
	}
	Result::Success.into()
}

pub fn webview_eval(ctx: &mut impl Ctx, webview: Rid, string_ptr: Ptr, len: u32) -> FFIResult {
	let Ok(source) = ctx.read_string(string_ptr, len) else {
		return Result::InvalidString.into();
	};
	let Some(view) = ctx.host().store.get_mut(webview).and_then(StoreItem::as_webview) else {
		return Result::InvalidHandler.into();
	};
	match view.eval(&source) {
		Ok(value) => ctx.host().store.store(StoreItem::String(value)),
		Err(msg) => fail(ctx, msg),
	}
}

pub fn webview_eval_async(
	ctx: &mut impl Ctx,
	webview: Rid,
	string_ptr: Ptr,
	len: u32,
) -> FFIResult {
	let Ok(source) = ctx.read_string(string_ptr, len) else {
		return Result::InvalidString.into();
	};
	let Some(view) = ctx.host().store.get_mut(webview).and_then(StoreItem::as_webview) else {
		return Result::InvalidHandler.into();
	};
	match view.eval_async(&source) {
		Ok(value) => ctx.host().store.store(StoreItem::String(value)),
		Err(msg) => fail(ctx, msg),
	}
}

pub fn webview_add_user_script(
	ctx: &mut impl Ctx,
	webview: Rid,
	string_ptr: Ptr,
	len: u32,
	at_document_end: i32,
	_for_main_frame_only: i32,
) -> FFIResult {
	let Ok(source) = ctx.read_string(string_ptr, len) else {
		return Result::InvalidString.into();
	};
	let Some(view) = ctx.host().store.get_mut(webview).and_then(StoreItem::as_webview) else {
		return Result::InvalidHandler.into();
	};
	if view.add_user_script(source, at_document_end != 0) {
		Result::Success.into()
	} else {
		Result::MissingResult.into()
	}
}

pub fn webview_get_cookies(ctx: &mut impl Ctx, webview: Rid) -> FFIResult {
	unsupported(ctx, webview, "webview_get_cookies", "the sandbox has no cookie store")
}

// The signature is fixed by the source ABI
#[allow(clippy::too_many_arguments)]
pub fn webview_delete_cookie(
	ctx: &mut impl Ctx,
	webview: Rid,
	_name_ptr: Ptr,
	_name_len: u32,
	_value_ptr: Ptr,
	_value_len: u32,
	_domain_ptr: Ptr,
	_domain_len: u32,
) -> FFIResult {
	unsupported(ctx, webview, "webview_delete_cookie", "the sandbox has no cookie store")
}

// An unsupported function still validates the webview rid first (aligned with iOS's
// InvalidHandler priority); the other parameters are not validated: the operation itself
// is unsupported, so the parameters have no consumer
fn unsupported(ctx: &mut impl Ctx, webview: Rid, name: &str, why: &str) -> FFIResult {
	if ctx.host().store.get_mut(webview).and_then(StoreItem::as_webview).is_none() {
		return Result::InvalidHandler.into();
	}
	ctx.host().log(&format!("{name} is not supported by the sandbox: {why}"));
	Result::MissingResult.into()
}
