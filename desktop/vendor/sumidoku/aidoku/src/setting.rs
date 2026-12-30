use serde::{Deserialize, Serialize, ser::SerializeStruct};
use std::borrow::Cow;

/// How deep groups and pages may lie in each other. An app shows two or three; each one read is a call in a call, and
/// a stack that's full ends the whole program
const DEEPEST: usize = 16;

thread_local!(static DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

/// One more setting in a setting, for as long as this is kept
struct Deeper;

impl Deeper {
	fn go() -> Option<Self> {
		let depth = DEPTH.get();
		(depth < DEEPEST).then(|| {
			DEPTH.set(depth + 1);
			Self
		})
	}
}

impl Drop for Deeper {
	fn drop(&mut self) {
		DEPTH.set(DEPTH.get() - 1);
	}
}

/// A setting that is shown in the source settings page.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
	pub key: Cow<'static, str>,
	pub title: Cow<'static, str>,
	pub notification: Option<Cow<'static, str>>,
	pub requires: Option<Cow<'static, str>>,
	pub requires_false: Option<Cow<'static, str>>,
	pub refreshes: Option<Vec<Cow<'static, str>>>,
	pub value: SettingValue,
}

impl Serialize for Setting {
	fn serialize<S>(&self, serializer: S) -> core::result::Result<S::Ok, S::Error>
	where
		S: serde::Serializer,
	{
		let mut state = serializer.serialize_struct("Setting", 8)?;
		state.serialize_field("type", &self.value.raw_value())?;
		state.serialize_field("key", &self.key)?;
		state.serialize_field("title", &self.title)?;
		state.serialize_field("notification", &self.notification)?;
		state.serialize_field("requires", &self.requires)?;
		state.serialize_field("requires_false", &self.requires_false)?;
		state.serialize_field("refreshes", &self.refreshes)?;
		state.serialize_field("value", &self.value)?;
		state.end()
	}
}

impl<'de> Deserialize<'de> for Setting {
	fn deserialize<D>(deserializer: D) -> core::result::Result<Self, D::Error>
	where
		D: serde::Deserializer<'de>,
	{
		use serde::de::{Error, SeqAccess, Visitor};

		struct SettingVisitor;

		impl<'de> Visitor<'de> for SettingVisitor {
			type Value = Setting;

			fn expecting(&self, formatter: &mut core::fmt::Formatter) -> core::fmt::Result {
				formatter.write_str("a Setting")
			}

			fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> core::result::Result<Setting, A::Error> {
				fn missing<E: Error>(field: &'static str) -> E {
					E::custom(format_args!("missing setting field {field}"))
				}
				let _deeper = Deeper::go().ok_or_else(|| A::Error::custom("too many settings in settings"))?;
				let _ty: Cow<'static, str> = seq.next_element()?.ok_or_else(|| missing("type"))?;
				let key: Cow<'static, str> = seq.next_element()?.ok_or_else(|| missing("key"))?;
				let title: Cow<'static, str> = seq.next_element()?.ok_or_else(|| missing("title"))?;
				let notification: Option<Cow<'static, str>> =
					seq.next_element()?.ok_or_else(|| missing("notification"))?;
				let requires: Option<Cow<'static, str>> =
					seq.next_element()?.ok_or_else(|| missing("requires"))?;
				let requires_false: Option<Cow<'static, str>> =
					seq.next_element()?.ok_or_else(|| missing("requires_false"))?;
				let refreshes: Option<Vec<Cow<'static, str>>> =
					seq.next_element()?.ok_or_else(|| missing("refreshes"))?;
				let value: SettingValue = seq.next_element()?.ok_or_else(|| missing("value"))?;
				Ok(Setting {
					key,
					title,
					notification,
					requires,
					requires_false,
					refreshes,
					value,
				})
			}
		}

		deserializer.deserialize_struct("Setting", &[""; 8], SettingVisitor)
	}
}

/// A login method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginMethod {
	/// Basic authentication with username and password.
	Basic,
	/// OAuth authentication.
	OAuth,
	/// Authentication via a web view.
	Web,
}

impl Serialize for LoginMethod {
	fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
	where
		S: serde::Serializer,
	{
		match self {
			Self::Basic => serializer.serialize_str("basic"),
			Self::OAuth => serializer.serialize_str("oauth"),
			Self::Web => serializer.serialize_str("web"),
		}
	}
}

impl<'de> Deserialize<'de> for LoginMethod {
	fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
	where
		D: serde::Deserializer<'de>,
	{
		let s = <Cow<'static, str>>::deserialize(deserializer)?;
		match s.as_ref() {
			"basic" => Ok(Self::Basic),
			"oauth" => Ok(Self::OAuth),
			"web" => Ok(Self::Web),
			other => Err(serde::de::Error::custom(format_args!("unknown login method {other}"))),
		}
	}
}

/// The kind of setting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SettingValue {
	/// A group of settings.
	Group {
		/// Optional footer text for the group.
		footer: Option<Cow<'static, str>>,
		/// The settings contained in this group.
		items: Vec<Setting>,
	},
	/// A page that allows selection of a single value.
	Select {
		/// The values of the options.
		values: Vec<Cow<'static, str>>,
		/// Optional display titles for the options. If not provided, the values will be used as titles.
		titles: Option<Vec<Cow<'static, str>>>,
		/// Whether to require authentication to open the page for this setting.
		auth_to_open: Option<bool>,
		/// The default selected value.
		default: Option<String>,
	},
	/// A page that allows selection of multiple values.
	MultiSelect {
		/// The values of the options.
		values: Vec<Cow<'static, str>>,
		/// Optional display titles for the options. If not provided, the values will be used as titles.
		titles: Option<Vec<Cow<'static, str>>>,
		/// Whether to require authentication to open the page for this setting.
		auth_to_open: Option<bool>,
		/// The default selected value(s).
		default: Option<Vec<String>>,
	},
	/// A toggle switch.
	Toggle {
		/// Optional subtitle text.
		subtitle: Option<Cow<'static, str>>,
		/// Whether to require authentication to turn the toggle off.
		auth_to_disable: Option<bool>,
		/// The default state of the toggle.
		default: bool,
	},
	/// A numeric stepper control.
	Stepper {
		/// The minimum allowed value.
		minimum_value: f64,
		/// The maximum allowed value.
		maximum_value: f64,
		/// Optional step increment value.
		step_value: Option<f64>,
		/// The default value.
		default: Option<f64>,
	},
	/// A segmented control.
	Segment {
		/// The options shown on the segments.
		options: Vec<Cow<'static, str>>,
		/// The default selected segment index.
		default: Option<i32>,
	},
	/// A text input field.
	Text {
		/// Optional placeholder text when the field is empty.
		placeholder: Option<Cow<'static, str>>,
		/// The autocapitalization type.
		autocapitalization_type: Option<i32>,
		/// Whether autocorrection should be disabled.
		autocorrection_disabled: Option<bool>,
		/// The keyboard type.
		keyboard_type: Option<i32>,
		/// The return key type.
		return_key_type: Option<i32>,
		/// Whether the text field is for secure entry (password).
		secure: Option<bool>,
		/// The default text value.
		default: Option<Cow<'static, str>>,
	},
	/// A clickable button.
	Button,
	/// A link to a URL.
	Link {
		/// The URL to open on press.
		url: Cow<'static, str>,
		/// Whether the link should open in an external browser.
		external: Option<bool>,
	},
	/// A login control.
	Login {
		/// The authentication method to use.
		method: LoginMethod,
		/// The authentication URL.
		url: Option<Cow<'static, str>>,
		/// An optional defaults key to fetch the URL from.
		url_key: Option<Cow<'static, str>>,
		/// The title for the logout button. If not provided, the title will be "Log Out".
		logout_title: Option<Cow<'static, str>>,
		/// Whether to use PKCE for the OAuth flow.
		pkce: bool,
		/// The token URL for OAuth.
		token_url: Option<Cow<'static, str>>,
		/// The callback scheme for OAuth.
		callback_scheme: Option<Cow<'static, str>>,
		/// Whether to prompt for an email instead of username for basic authentication.
		use_email: bool,
		/// An array of localStorage keys to extract after login.
		local_storage_keys: Option<Vec<String>>,
		/// Whether to clear cookies from the web view on log out.
		clear_cookies_on_log_out: bool,
	},
	/// A page of settings.
	Page {
		/// The settings contained in this page.
		items: Vec<Setting>,
		/// Whether to display the title inline.
		inline_title: Option<bool>,
		/// Whether to require authentication to open the page.
		auth_to_open: Option<bool>,
		/// An icon to be displayed along with the page title.
		icon: Option<PageIcon>,
		/// An optional string to display under the title in a header view (an icon must also be provided).
		info: Option<String>,
	},
	/// A list that can be edited by the user.
	EditableList {
		/// Optional maximum number of lines.
		line_limit: Option<i32>,
		/// Whether to display the list inline.
		inline: bool,
		/// Optional placeholder text for new items.
		placeholder: Option<Cow<'static, str>>,
		/// The default list items.
		default: Option<Vec<Cow<'static, str>>>,
	},
	/// An inline picker that allows selection of a single value.
	Picker {
		/// The values of the options.
		values: Vec<Cow<'static, str>>,
		/// Optional display titles for the options. If not provided, the values will be used as titles.
		titles: Option<Vec<Cow<'static, str>>>,
		/// The default selected value.
		default: Option<String>,
	},
}

impl SettingValue {
	fn raw_value(&self) -> &str {
		match self {
			Self::Group { .. } => "group",
			Self::Select { .. } => "select",
			Self::MultiSelect { .. } => "multi-select",
			Self::Toggle { .. } => "switch",
			Self::Stepper { .. } => "stepper",
			Self::Segment { .. } => "segment",
			Self::Text { .. } => "text",
			Self::Button => "button",
			Self::Link { .. } => "link",
			Self::Login { .. } => "login",
			Self::Page { .. } => "page",
			Self::EditableList { .. } => "editable-list",
			Self::Picker { .. } => "picker",
		}
	}
}

#[derive(Debug, Clone, PartialEq)]
pub enum PageIcon {
	System {
		name: String,
		color: String,
		inset: Option<i32>,
	},
	Url(String),
}

impl Serialize for PageIcon {
	fn serialize<S>(&self, serializer: S) -> core::result::Result<S::Ok, S::Error>
	where
		S: serde::Serializer,
	{
		let mut state = serializer.serialize_struct(
			"Setting",
			match self {
				Self::System { .. } => 2,
				Self::Url(_) => 1,
			},
		)?;
		match self {
			Self::System { name, color, inset } => {
				state.serialize_field("type", "system")?;
				state.serialize_field("name", name)?;
				state.serialize_field("color", color)?;
				state.serialize_field("inset", inset)?;
			}
			Self::Url(url) => {
				state.serialize_field("type", "url")?;
				state.serialize_field("url", url)?;
			}
		}
		state.end()
	}
}

impl<'de> Deserialize<'de> for PageIcon {
	fn deserialize<D>(deserializer: D) -> core::result::Result<Self, D::Error>
	where
		D: serde::Deserializer<'de>,
	{
		use serde::de::{Error, SeqAccess, Visitor};

		struct PageIconVisitor;

		impl<'de> Visitor<'de> for PageIconVisitor {
			type Value = PageIcon;

			fn expecting(&self, formatter: &mut core::fmt::Formatter) -> core::fmt::Result {
				formatter.write_str("a PageIcon")
			}

			fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> core::result::Result<PageIcon, A::Error> {
				fn missing<E: Error>(field: &'static str) -> E {
					E::custom(format_args!("missing page icon field {field}"))
				}
				let ty: Cow<'static, str> = seq.next_element()?.ok_or_else(|| missing("type"))?;
				match ty.as_ref() {
					"system" => {
						let name: String = seq.next_element()?.ok_or_else(|| missing("name"))?;
						let color: String = seq.next_element()?.ok_or_else(|| missing("color"))?;
						let inset: Option<i32> = seq.next_element()?.ok_or_else(|| missing("inset"))?;
						Ok(PageIcon::System { name, color, inset })
					}
					"url" => {
						let url: String = seq.next_element()?.ok_or_else(|| missing("url"))?;
						Ok(PageIcon::Url(url))
					}
					other => Err(Error::custom(format_args!("unknown page icon type {other}"))),
				}
			}
		}

		deserializer.deserialize_struct("PageIcon", &[""; 4], PageIconVisitor)
	}
}
