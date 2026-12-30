use wasmi::Module;

#[derive(Debug, Clone)]
pub struct SourceFeatures {
	pub dynamic_settings: bool,
	pub page_image_processor: bool,
	pub cover_image_processor: bool,
	pub image_request: bool,
	pub base_url: bool,
	pub notification: bool,
	pub basic_login: bool,
	pub web_login: bool,
	pub migration: bool,
}

impl SourceFeatures {
	pub fn from_module(module: &Module) -> Self {
		let has = |name: &str| module.exports().any(|e| e.name() == name);
		Self {
			dynamic_settings: has("get_settings"),
			page_image_processor: has("process_page_image"),
			cover_image_processor: has("process_cover_image"),
			image_request: has("get_image_request"),
			base_url: has("get_base_url"),
			notification: has("handle_notification"),
			basic_login: has("handle_basic_login"),
			web_login: has("handle_web_login"),
			migration: has("handle_key_migration"),
		}
	}
}
