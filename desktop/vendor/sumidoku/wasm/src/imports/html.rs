use crate::{
	html_dom::{HtmlDocument, HtmlNode, QueryRoot, select_str},
	runtime::{
		env::Ctx,
		store::{FFIResult, Ptr, Rid, StoreItem},
	},
};

enum Result {
	// Success,
	InvalidDescriptor,
	InvalidString,
	// InvalidHtml,
	InvalidQuery,
	#[allow(clippy::enum_variant_names)]
	NoResult,
	// SwiftSoupError,
}

impl From<Result> for i32 {
	fn from(result: Result) -> Self {
		match result {
			// Result::Success => 0,
			Result::InvalidDescriptor => -1,
			Result::InvalidString => -2,
			Result::InvalidQuery => -4,
			Result::NoResult => -5,
			// Result::SwiftSoupError => -6,
		}
	}
}

enum Kind {
	Unknown,
	Node,
	TextNode,
	// DataNode,
	Comment,
	Element,
	ElementList,
	Document,
}

impl From<Kind> for i32 {
	fn from(value: Kind) -> Self {
		match value {
			Kind::Unknown => 0,
			Kind::Node => 1,
			Kind::TextNode => 2,
			// Kind::DataNode => 3,
			Kind::Comment => 4,
			Kind::Element => 5,
			Kind::ElementList => 6,
			Kind::Document => 7,
		}
	}
}

pub fn parse(
	ctx: &mut impl Ctx,
	html_ptr: Ptr,
	html_len: u32,
	base_url_ptr: Ptr,
	base_url_len: u32,
) -> FFIResult {
	let Ok(text) = ctx.read_string(html_ptr, html_len) else {
		return Result::InvalidString.into();
	};
	let Ok(base_url_string) = ctx.read_string(base_url_ptr, base_url_len) else {
		return Result::InvalidString.into();
	};
	let Some(document) = HtmlDocument::parse(&text, Some(&base_url_string)) else {
		return Result::NoResult.into();
	};
	ctx.host()
		.store
		.store(StoreItem::HtmlDocument(document))
}
pub fn parse_fragment(
	ctx: &mut impl Ctx,
	html_ptr: Ptr,
	html_len: u32,
	base_url_ptr: Ptr,
	base_url_len: u32,
) -> FFIResult {
	let Ok(text) = ctx.read_string(html_ptr, html_len) else {
		return Result::InvalidString.into();
	};
	let Ok(base_url_string) = ctx.read_string(base_url_ptr, base_url_len) else {
		return Result::InvalidString.into();
	};
	let Some(document) = HtmlDocument::parse_fragment(&text, Some(&base_url_string)) else {
		return Result::NoResult.into();
	};
	ctx.host()
		.store
		.store(StoreItem::HtmlDocument(document))
}
pub fn escape(ctx: &mut impl Ctx, text_ptr: Ptr, text_len: u32) -> FFIResult {
	let Ok(text) = ctx.read_string(text_ptr, text_len) else {
		return Result::InvalidString.into();
	};
	ctx.host().store.store(StoreItem::String(escape_str(&text)))
}
pub fn unescape(ctx: &mut impl Ctx, text_ptr: Ptr, text_len: u32) -> FFIResult {
	let Ok(text) = ctx.read_string(text_ptr, text_len) else {
		return Result::InvalidString.into();
	};
	ctx.host()
		.store
		.store(StoreItem::String(unescape_str(&text)))
}

pub(crate) fn escape_str(text: &str) -> String {
	let mut escaped = String::with_capacity(text.len());
	for c in text.chars() {
		match c {
			'&' => escaped.push_str("&amp;"),
			'<' => escaped.push_str("&lt;"),
			'>' => escaped.push_str("&gt;"),
			_ => escaped.push(c),
		}
	}
	escaped
}

pub(crate) fn unescape_str(text: &str) -> String {
	html_escape::decode_html_entities(text).into_owned()
}

pub fn kind(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	fn kind_from_node(node: &HtmlNode) -> Kind {
		if node.is_element() {
			Kind::Element
		} else if node.is_comment() {
			Kind::Comment
		} else if node.is_text() {
			Kind::TextNode
		} else if node.is_document() {
			Kind::Document
		} else {
			Kind::Node
		}
	}
	match item {
		StoreItem::HtmlElement(element) => kind_from_node(&element.0),
		StoreItem::HtmlNode(node) => kind_from_node(node),
		StoreItem::HtmlDocument(_) => Kind::Document,
		StoreItem::HtmlElementList(_) => Kind::ElementList,
		_ => Kind::Unknown,
	}
	.into()
}

pub fn child_nodes(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_node() {
		let Some(nodes) = element.child_nodes() else {
			return Result::NoResult.into();
		};
		ctx.host().store.store(StoreItem::HtmlNodeList(nodes))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn has_attr(ctx: &mut impl Ctx, rid: Rid, attr_ptr: Ptr, attr_len: u32) -> i32 {
	let Ok(attr) = ctx.read_string(attr_ptr, attr_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_element() {
		if element.has_attr(&attr) { 1 } else { 0 }
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn set_attr(
	ctx: &mut impl Ctx,
	rid: Rid,
	key_ptr: Ptr,
	key_len: u32,
	value_ptr: Ptr,
	value_len: u32,
) -> FFIResult {
	let Ok(key) = ctx.read_string(key_ptr, key_len) else {
		return Result::InvalidString.into();
	};
	let Ok(value) = ctx.read_string(value_ptr, value_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	// The client has set_attr on both Node and Element; text/comment nodes cannot hold attributes, so report InvalidDescriptor
	let Some(node) = item.as_html_node() else {
		return Result::InvalidDescriptor.into();
	};
	if !node.is_element() {
		return Result::InvalidDescriptor.into();
	}
	if node.set_attr(&key, &value).is_none() {
		return Result::NoResult.into();
	}
	0
}
pub fn remove_attr(
	ctx: &mut impl Ctx,
	rid: Rid,
	attr_ptr: Ptr,
	attr_len: u32,
) -> FFIResult {
	let Ok(attr) = ctx.read_string(attr_ptr, attr_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let Some(node) = item.as_html_node() else {
		return Result::InvalidDescriptor.into();
	};
	if !node.is_element() {
		return Result::InvalidDescriptor.into();
	}
	if node.remove_attr(&attr).is_none() {
		return Result::NoResult.into();
	}
	0
}

pub fn set_text(ctx: &mut impl Ctx, rid: Rid, text_ptr: Ptr, text_len: u32) -> FFIResult {
	let Ok(text) = ctx.read_string(text_ptr, text_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let Some(element) = item.as_html_element() else {
		return Result::InvalidDescriptor.into();
	};
	if element.0.set_text(&text).is_none() {
		return Result::NoResult.into();
	}
	0
}
pub fn set_html(ctx: &mut impl Ctx, rid: Rid, html_ptr: Ptr, html_len: u32) -> FFIResult {
	let Ok(html) = ctx.read_string(html_ptr, html_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let Some(element) = item.as_html_element() else {
		return Result::InvalidDescriptor.into();
	};
	if element.0.set_html(&html).is_none() {
		return Result::NoResult.into();
	}
	0
}
pub fn prepend(ctx: &mut impl Ctx, rid: Rid, html_ptr: Ptr, html_len: u32) -> FFIResult {
	let Ok(html) = ctx.read_string(html_ptr, html_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let Some(element) = item.as_html_element() else {
		return Result::InvalidDescriptor.into();
	};
	if element.0.prepend_html(&html).is_none() {
		return Result::NoResult.into();
	}
	0
}
pub fn append(ctx: &mut impl Ctx, rid: Rid, html_ptr: Ptr, html_len: u32) -> FFIResult {
	let Ok(html) = ctx.read_string(html_ptr, html_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let Some(element) = item.as_html_element() else {
		return Result::InvalidDescriptor.into();
	};
	if element.0.append_html(&html).is_none() {
		return Result::NoResult.into();
	}
	0
}
pub fn children(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_element() {
		let Some(elements) = element.children() else {
			return Result::NoResult.into();
		};
		ctx.host()
			.store
			.store(StoreItem::HtmlElementList(elements))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn base_uri(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};

	if let Some(element) = item.as_html_element() {
		let Some(base_uri) = element.0.base_uri.as_ref() else {
			return Result::NoResult.into();
		};
		let uri = base_uri.to_string();
		ctx.host().store.store(StoreItem::String(uri))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn own_text(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_element() {
		let Some(text) = element.own_text() else {
			return Result::NoResult.into();
		};
		ctx.host().store.store(StoreItem::String(text))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn data(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_element() {
		let Some(data) = element.data() else {
			return Result::NoResult.into();
		};
		ctx.host().store.store(StoreItem::String(data))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn id(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_element() {
		let Some(id) = element.id() else {
			return Result::NoResult.into();
		};
		ctx.host().store.store(StoreItem::String(id))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn tag_name(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_element() {
		let Some(tag) = element.tag_name() else {
			return Result::NoResult.into();
		};
		ctx.host().store.store(StoreItem::String(tag))
	} else {
		Result::InvalidDescriptor.into()
	}
}

pub fn class_name(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_element() {
		let Some(class) = element.class_name() else {
			return Result::NoResult.into();
		};
		ctx.host().store.store(StoreItem::String(class))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn has_class(
	ctx: &mut impl Ctx,
	rid: Rid,
	class_ptr: Ptr,
	class_len: u32,
) -> i32 {
	let Ok(class) = ctx.read_string(class_ptr, class_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_element() {
		if element.has_class(&class) { 1 } else { 0 }
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn add_class(
	ctx: &mut impl Ctx,
	rid: Rid,
	class_ptr: Ptr,
	class_len: u32,
) -> FFIResult {
	let Ok(class) = ctx.read_string(class_ptr, class_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let Some(element) = item.as_html_element() else {
		return Result::InvalidDescriptor.into();
	};
	if element.0.add_class(&class).is_none() {
		return Result::NoResult.into();
	}
	0
}
pub fn remove_class(
	ctx: &mut impl Ctx,
	rid: Rid,
	class_ptr: Ptr,
	class_len: u32,
) -> FFIResult {
	let Ok(class) = ctx.read_string(class_ptr, class_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let Some(element) = item.as_html_element() else {
		return Result::InvalidDescriptor.into();
	};
	if element.0.remove_class(&class).is_none() {
		return Result::NoResult.into();
	}
	0
}

pub fn first(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(elements) = item.as_html_element_list() {
		let Some(element) = elements.0.first().cloned() else {
			return Result::InvalidDescriptor.into();
		};
		ctx.host().store.store(StoreItem::HtmlElement(element))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn last(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(elements) = item.as_html_element_list() {
		let Some(element) = elements.0.last().cloned() else {
			return Result::InvalidDescriptor.into();
		};
		ctx.host().store.store(StoreItem::HtmlElement(element))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn get(ctx: &mut impl Ctx, rid: Rid, index: u32) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(elements) = item.as_html_element_list() {
		let Some(element) = elements.0.get(index as usize).cloned() else {
			return Result::InvalidDescriptor.into();
		};
		ctx.host().store.store(StoreItem::HtmlElement(element))
	} else if let StoreItem::HtmlNodeList(nodes) = item {
		let Some(node) = nodes.get(index as usize).cloned() else {
			return Result::InvalidDescriptor.into();
		};
		ctx.host().store.store(StoreItem::HtmlNode(node))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn size(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	match item {
		StoreItem::HtmlNodeList(list) => list.len() as FFIResult,
		StoreItem::HtmlElementList(elements) => elements.0.len() as i32,
		_ => Result::InvalidDescriptor.into(),
	}
}

pub fn parent(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_element() {
		let Some(parent) = element.parent() else {
			return Result::NoResult.into();
		};
		ctx.host().store.store(StoreItem::HtmlElement(parent))
	} else if let Some(node) = item.as_html_node() {
		let Some(parent) = node.parent() else {
			return Result::NoResult.into();
		};
		ctx.host().store.store(StoreItem::HtmlNode(parent))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn siblings(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_element() {
		let Some(elements) = element.siblings() else {
			return Result::NoResult.into();
		};
		ctx.host()
			.store
			.store(StoreItem::HtmlElementList(elements))
	} else if let Some(node) = item.as_html_node() {
		let Some(nodes) = node.siblings() else {
			return Result::NoResult.into();
		};
		ctx.host().store.store(StoreItem::HtmlNodeList(nodes))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn next(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_element() {
		let Some(next_element) = element.next_sibling() else {
			return Result::NoResult.into();
		};
		ctx.host()
			.store
			.store(StoreItem::HtmlElement(next_element))
	} else if let Some(node) = item.as_html_node() {
		let Some(next_node) = node.next_sibling() else {
			return Result::NoResult.into();
		};
		ctx.host().store.store(StoreItem::HtmlNode(next_node))
	} else {
		Result::InvalidDescriptor.into()
	}
}
pub fn previous(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(element) = item.as_html_element() {
		let Some(prev_element) = element.prev_sibling() else {
			return Result::NoResult.into();
		};
		ctx.host()
			.store
			.store(StoreItem::HtmlElement(prev_element))
	} else if let Some(node) = item.as_html_node() {
		let Some(prev_node) = node.prev_sibling() else {
			return Result::NoResult.into();
		};
		ctx.host().store.store(StoreItem::HtmlNode(prev_node))
	} else {
		Result::InvalidDescriptor.into()
	}
}

pub fn attr(ctx: &mut impl Ctx, rid: Rid, key_ptr: u32, key_len: u32) -> FFIResult {
	let Ok(key) = ctx.read_string(key_ptr, key_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let attr = if let Some(element) = item.as_html_element() {
		element.attr(&key)
	} else if let Some(elements) = item.as_html_element_list() {
		elements.attr(&key)
	} else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(attr) = attr {
		ctx.host().store.store(StoreItem::String(attr))
	} else {
		Result::NoResult.into()
	}
}
pub fn outer_html(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let attr = if let Some(element) = item.as_html_element() {
		element.outer_html()
	} else if let Some(elements) = item.as_html_element_list() {
		elements.outer_html()
	} else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(attr) = attr {
		ctx.host().store.store(StoreItem::String(attr))
	} else {
		Result::NoResult.into()
	}
}
pub fn remove(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	// The client's Element.remove and ElementList.remove share this function
	if let Some(element) = item.as_html_element() {
		if element.0.detach().is_none() {
			return Result::NoResult.into();
		}
		return 0;
	}
	if let Some(elements) = item.as_html_element_list() {
		for element in &elements.0 {
			if element.0.detach().is_none() {
				return Result::NoResult.into();
			}
		}
		return 0;
	}
	Result::InvalidDescriptor.into()
}

pub fn select(
	ctx: &mut impl Ctx,
	rid: Rid,
	query_ptr: Ptr,
	query_len: u32,
) -> FFIResult {
	let Ok(string) = ctx.read_string(query_ptr, query_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	// The Aidoku host's select does not distinguish Document/Element, and SwiftSoup
	// returns empty Elements on no match — an empty result always stores an empty list;
	// None is reserved for invalid queries
	let root = if let Some(document) = item.as_html_document() {
		QueryRoot::Document(document)
	} else if let Some(element) = item.as_html_element() {
		QueryRoot::Element(element)
	} else if let Some(elements) = item.as_html_element_list() {
		QueryRoot::List(elements)
	} else {
		return Result::InvalidDescriptor.into();
	};
	match select_str(root, &string) {
		Ok(elements) => ctx.host()
			.store
			.store(StoreItem::HtmlElementList(elements)),
		Err(()) => Result::InvalidQuery.into(),
	}
}
pub fn select_first(
	ctx: &mut impl Ctx,
	rid: Rid,
	query_ptr: Ptr,
	query_len: u32,
) -> FFIResult {
	let Ok(string) = ctx.read_string(query_ptr, query_len) else {
		return Result::InvalidString.into();
	};
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let root = if let Some(document) = item.as_html_document() {
		QueryRoot::Document(document)
	} else if let Some(element) = item.as_html_element() {
		QueryRoot::Element(element)
	} else if let Some(elements) = item.as_html_element_list() {
		QueryRoot::List(elements)
	} else {
		return Result::InvalidDescriptor.into();
	};
	match select_str(root, &string) {
		Ok(elements) => match elements.0.into_iter().next() {
			Some(first) => ctx.host().store.store(StoreItem::HtmlElement(first)),
			None => Result::NoResult.into(),
		},
		Err(()) => Result::InvalidQuery.into(),
	}
}
pub fn text(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let text = if let Some(element) = item.as_html_element() {
		element.text(true)
	} else if let Some(node) = item.as_html_node() {
		node.text()
	} else if let Some(elements) = item.as_html_element_list() {
		elements.text(true)
	} else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(text) = text {
		ctx.host().store.store(StoreItem::String(text))
	} else {
		Result::NoResult.into()
	}
}
pub fn untrimmed_text(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let attr = if let Some(element) = item.as_html_element() {
		element.text(false)
	} else if let Some(elements) = item.as_html_element_list() {
		elements.text(false)
	} else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(attr) = attr {
		ctx.host().store.store(StoreItem::String(attr))
	} else {
		Result::NoResult.into()
	}
}
pub fn html(ctx: &mut impl Ctx, rid: Rid) -> FFIResult {
	let Some(item) = ctx.host().store.get_mut(rid) else {
		return Result::InvalidDescriptor.into();
	};
	let attr = if let Some(element) = item.as_html_element() {
		element.html()
	} else if let Some(elements) = item.as_html_element_list() {
		elements.html()
	} else {
		return Result::InvalidDescriptor.into();
	};
	if let Some(attr) = attr {
		ctx.host().store.store(StoreItem::String(attr))
	} else {
		Result::NoResult.into()
	}
}
