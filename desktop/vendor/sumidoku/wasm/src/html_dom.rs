use ego_tree::NodeId;
use crate::nesting::selector_too_deep;
use crate::runtime::held::Held;
use crate::runtime::stop::stopped;
use html5ever::driver::{self, ParseOpts};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{Attribute, LocalName, QualName, local_name, ns};
use regex::Regex;
use scraper::{CaseSensitivity, ElementRef, Html, HtmlTreeSink, Selector};
use scraper::node::{Node, Text};
use std::time::{Duration, Instant};
use std::{cell::RefCell, ops::Deref, rc::Rc};
use url::Url;

pub fn clean_html_text(html: &str) -> String {
	let Some((fragment, _held)) = read_html(html, true) else {
		return String::new();
	};
	fragment
		.root_element()
		.text()
		.collect::<Vec<_>>()
		.join(" ")
		.split_whitespace()
		.collect::<Vec<_>>()
		.join(" ")
}

/// A page, and what it takes: its elements keep it in memory after the document itself is given back
#[derive(Debug)]
pub struct Tree {
	html: RefCell<Html>,
	held: RefCell<Held>,
}

impl Deref for Tree {
	type Target = RefCell<Html>;

	fn deref(&self) -> &Self::Target {
		&self.html
	}
}

impl Tree {
	/// Something is written into it. What's taken out stays in the tree, so it only grows. None when that's too much
	fn grow(&self, bytes: usize) -> Option<()> {
		self.held.borrow_mut().grow(bytes + NODE).then_some(())
	}
}

/// About what one element or piece of text takes in a tree
const NODE: usize = 256;
/// Large pages have a hundred thousand
const NODES_MAX: usize = 1_500_000;
/// Longer than any page takes to read
const READ_MAX: Duration = Duration::from_secs(15);

/// So many elements may come between two looks
const BETWEEN: usize = 200_000;

/// A page's tree. A few tags can make a tree of any size (every paragraph gets a copy of what was left open before it) or
/// take any time, so it's read in pieces, with a look at how it's going. One tag makes about as many elements as there are
/// already at the most, so a small tree gets many tags at once and a large one gets them one by one.
pub(crate) fn read_html(text: &str, fragment: bool) -> Option<(Html, Held)> {
	let mut held = Held::take(text.len())?;
	let from = Instant::now();
	let mut parser = if fragment {
		let body = QualName::new(None, ns!(html), local_name!("body"));
		driver::parse_fragment(HtmlTreeSink::new(Html::new_fragment()), ParseOpts::default(), body, Vec::new(), false)
	} else {
		driver::parse_document(HtmlTreeSink::new(Html::new_document()), ParseOpts::default())
	};
	// the pieces share the one copy
	let whole = StrTendril::from(text);
	let (mut counted, mut at, mut end) = (0, 0, 0);
	let mut tags = 1;
	for piece in text.split_inclusive('>') {
		end += piece.len();
		tags -= 1;
		if tags > 0 && end < text.len() {
			continue;
		}
		parser.process(whole.subtendril(at as u32, (end - at) as u32));
		at = end;
		let nodes = parser.tokenizer.sink.sink.0.borrow().tree.values().len();
		if nodes > counted {
			if nodes > NODES_MAX || !held.grow((nodes - counted) * NODE) {
				return None;
			}
			counted = nodes;
		}
		if stopped() || from.elapsed() > READ_MAX {
			return None;
		}
		tags = (BETWEEN / (nodes + 1)).clamp(1, 64);
	}
	Some((parser.finish(), held))
}

/// The most elements one search gives, and the most text one answer has
const FOUND_MAX: usize = 1_000_000;
const TEXT_MAX: usize = 64 << 20;

/// More of what a search found. The parts of a list may lie in each other, and each finds the same again
fn found(out: &mut Vec<HtmlElement>, more: impl IntoIterator<Item = HtmlElement>) -> Result<(), ()> {
	for element in more {
		if out.len() >= FOUND_MAX {
			return Err(());
		}
		out.push(element);
	}
	if stopped() { Err(()) } else { Ok(()) }
}

/// The words of every element of a list, for the same reason
fn joined(parts: impl Iterator<Item = String>, between: &str) -> Option<String> {
	let mut out = String::new();
	for (i, part) in parts.enumerate() {
		if out.len() + part.len() > TEXT_MAX || stopped() {
			return None;
		}
		if i > 0 {
			out.push_str(between);
		}
		out.push_str(&part);
	}
	Some(out)
}

#[derive(Debug, Clone)]
pub struct HtmlDocument {
	pub html: Rc<Tree>,
	pub base_uri: Option<Rc<Url>>,
}

#[derive(Debug, Clone)]
pub struct HtmlElement(pub HtmlNode);

#[derive(Debug, Clone)]
pub struct HtmlNode {
	pub html: Rc<Tree>,
	pub base_uri: Option<Rc<Url>>,
	pub id: NodeId,
}

#[derive(Debug, Clone)]
pub struct HtmlElementList(pub Vec<HtmlElement>);

impl HtmlDocument {
	/// None when it's too large a page to keep
	pub fn parse(html: &str, base_uri: Option<&str>) -> Option<Self> {
		Self::of(read_html(html, false)?, base_uri)
	}

	pub fn parse_fragment(html: &str, base_uri: Option<&str>) -> Option<Self> {
		Self::of(read_html(html, true)?, base_uri)
	}

	fn of((html, held): (Html, Held), base_uri: Option<&str>) -> Option<Self> {
		Some(Self {
			html: Rc::new(Tree { html: RefCell::new(html), held: RefCell::new(held) }),
			base_uri: base_uri.and_then(|s| Url::parse(s).ok()).map(Rc::new),
		})
	}

	pub fn select(&self, selector: &Selector) -> HtmlElementList {
		let html = self.html.borrow();
		let elements: Vec<HtmlElement> = html
			.select_with_root(selector)
			.map(|element| {
				HtmlElement(HtmlNode {
					html: self.html.clone(),
					base_uri: self.base_uri.clone(),
					id: element.id(),
				})
			})
			.collect();

		HtmlElementList(elements)
	}
}

impl HtmlNode {
	pub fn is_element(&self) -> bool {
		let html = self.html.borrow();
		let Some(node) = html.tree.get(self.id) else {
			return false;
		};
		node.value().is_element()
	}

	pub fn is_document(&self) -> bool {
		let html = self.html.borrow();
		let Some(node) = html.tree.get(self.id) else {
			return false;
		};
		node.value().is_document()
	}

	pub fn is_text(&self) -> bool {
		let html = self.html.borrow();
		let Some(node) = html.tree.get(self.id) else {
			return false;
		};
		node.value().is_text()
	}

	pub fn is_comment(&self) -> bool {
		let html = self.html.borrow();
		let Some(node) = html.tree.get(self.id) else {
			return false;
		};
		node.value().is_comment()
	}

	pub fn child_nodes(&self) -> Option<Vec<HtmlNode>> {
		let html = self.html.borrow();
		let node = html.tree.get(self.id)?;
		Some(
			node.children()
				.map(|node| self.child_node(node.id()))
				.collect::<Vec<HtmlNode>>(),
		)
	}

	pub fn parent(&self) -> Option<HtmlNode> {
		let html = self.html.borrow();
		let node = html.tree.get(self.id)?;
		node.parent().map(|node| self.child_node(node.id()))
	}

	/// jsoup siblingNodes(): all child nodes of the parent excluding self, in document order;
	/// the node level does not filter to elements — text and comments are included
	pub fn siblings(&self) -> Option<Vec<HtmlNode>> {
		let html = self.html.borrow();
		let node = html.tree.get(self.id)?;
		let Some(parent) = node.parent() else {
			return Some(Vec::new());
		};
		Some(
			parent
				.children()
				.filter(|sibling| sibling.id() != self.id)
				.map(|sibling| self.child_node(sibling.id()))
				.collect::<Vec<HtmlNode>>(),
		)
	}

	/// Immediately adjacent sibling (text/comments count too): no element filtering at the node level; element-level navigation lives on HtmlElement
	pub fn next_sibling(&self) -> Option<HtmlNode> {
		let html = self.html.borrow();
		let node = html.tree.get(self.id)?;
		node.next_sibling().map(|node| self.child_node(node.id()))
	}

	pub fn prev_sibling(&self) -> Option<HtmlNode> {
		let html = self.html.borrow();
		let node = html.tree.get(self.id)?;
		node.prev_sibling().map(|node| self.child_node(node.id()))
	}

	pub fn text(&self) -> Option<String> {
		let html = self.html.borrow();
		let node = html.tree.get(self.id)?;
		node.value().as_text().map(|text| text.deref().into())
	}

	/// None = the node is no longer in the tree. Non-element nodes report None too: ego-tree
	/// only hangs attributes on elements — this is the difference from upstream jsoup's Node.attr
	/// (the upstream host does not implement that function, so no ABI conflict)
	pub fn set_attr(&self, key: &str, value: &str) -> Option<()> {
		self.html.grow(key.len() + value.len())?;
		self.replace_attrs(|attrs| {
			if let Some(existing) = attrs.iter_mut().find(|(k, _)| k == key) {
				existing.1 = value.to_string();
			} else {
				attrs.push((key.to_string(), value.to_string()));
			}
		})
	}

	/// jsoup removeAttr: succeeds even when the attribute does not exist
	pub fn remove_attr(&self, key: &str) -> Option<()> {
		self.replace_attrs(|attrs| attrs.retain(|(k, _)| k != key))
	}

	/// jsoup Element.text(String): clears the child nodes and replaces them with a single text node
	pub fn set_text(&self, text: &str) -> Option<()> {
		self.html.grow(text.len())?;
		let mut html = self.html.borrow_mut();
		let mut node = html.tree.get_mut(self.id)?;
		if !matches!(node.value(), Node::Element(_)) {
			return None;
		}
		detach_children(&mut node);
		node.append(Node::Text(Text { text: text.into() }));
		Some(())
	}

	/// jsoup Element.html(String): parses the fragment and replaces all child nodes
	pub fn set_html(&self, fragment: &str) -> Option<()> {
		self.splice(fragment, Splice::Replace)
	}

	pub fn prepend_html(&self, fragment: &str) -> Option<()> {
		self.splice(fragment, Splice::Prepend)
	}

	pub fn append_html(&self, fragment: &str) -> Option<()> {
		self.splice(fragment, Splice::Append)
	}

	/// Class reads and writes both go through class-attribute rewriting: jsoup semantics are
	/// "split on whitespace, dedupe keeping order, write back after set operations";
	/// removeClass keeps the emptied class attribute (jsoup classNames(set) always writes back)
	pub fn add_class(&self, class: &str) -> Option<()> {
		self.html.grow(class.len())?;
		self.replace_attrs(|attrs| {
			let mut classes = normalized_classes(attrs);
			if !classes.iter().any(|c| c == class) {
				classes.push(class.to_string());
			}
			set_class_attr(attrs, classes);
		})
	}

	pub fn remove_class(&self, class: &str) -> Option<()> {
		self.replace_attrs(|attrs| {
			let mut classes = normalized_classes(attrs);
			classes.retain(|c| c != class);
			set_class_attr(attrs, classes);
		})
	}

	/// ego-tree detach only cuts the parent/child/sibling links; the subtree stays whole in
	/// the arena: a removed element remains readable/writable afterwards (matching jsoup,
	/// where the element object is still usable after remove), it is just unreachable from
	/// the document root
	pub fn detach(&self) -> Option<()> {
		let mut html = self.html.borrow_mut();
		html.tree.get_mut(self.id)?.detach();
		Some(())
	}

	fn splice(&self, fragment: &str, mode: Splice) -> Option<()> {
		let (frag, held) = read_html(fragment, true)?;
		self.html.grow(held.bytes())?;
		drop(held);
		let mut html = self.html.borrow_mut();
		// extend_tree merges the fragment tree in (as an orphan subtree); the html5ever
		// fragment algorithm creates an <html> wrapper element whose children are the content nodes
		let frag_root_id = html.tree.extend_tree(frag.tree).id();
		let container_id = fragment_container(&html.tree, frag_root_id);
		let mut node = html.tree.get_mut(self.id)?;
		if !matches!(node.value(), Node::Element(_)) {
			return None;
		}
		if mode == Splice::Replace {
			detach_children(&mut node);
		}
		// reparent_from_id_* moves the whole child-node list at once; the relative order inside the fragment is preserved
		match mode {
			Splice::Prepend => node.reparent_from_id_prepend(container_id),
			_ => node.reparent_from_id_append(container_id),
		}
		Some(())
	}

	fn replace_attrs(&self, f: impl FnOnce(&mut Vec<(String, String)>)) -> Option<()> {
		let mut html = self.html.borrow_mut();
		let mut node = html.tree.get_mut(self.id)?;
		let Node::Element(element) = node.value() else {
			return None;
		};
		// Element's id/classes are OnceCell-cached; mutating attrs directly would leave
		// .class/#id selectors reading stale values — a full Element::new rebuild is
		// required to invalidate the cache
		let mut attrs: Vec<(String, String)> = element
			.attrs()
			.map(|(k, v)| (k.to_string(), v.to_string()))
			.collect();
		let name = element.name.clone();
		f(&mut attrs);
		*element = scraper::node::Element::new(
			name,
			attrs
				.into_iter()
				.map(|(k, v)| Attribute {
					name: QualName::new(None, ns!(), LocalName::from(k.as_str())),
					value: v.into(),
				})
				.collect(),
		);
		Some(())
	}

	fn child_node(&self, id: NodeId) -> HtmlNode {
		HtmlNode {
			html: self.html.clone(),
			base_uri: self.base_uri.clone(),
			id,
		}
	}
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Splice {
	Prepend,
	Append,
	Replace,
}

fn detach_children(node: &mut ego_tree::NodeMut<'_, Node>) {
	let children: Vec<NodeId> = node.as_ref().children().map(|child| child.id()).collect();
	for id in children {
		if let Some(mut child) = node.tree().get_mut(id) {
			child.detach();
		}
	}
}

/// Content container of a fragment tree: unwrap it when there is exactly one <html> child element, otherwise use the root directly
fn fragment_container(tree: &ego_tree::Tree<Node>, root_id: NodeId) -> NodeId {
	let Some(root) = tree.get(root_id) else {
		return root_id;
	};
	let mut children = root.children();
	let (Some(first), None) = (children.next(), children.next()) else {
		return root_id;
	};
	match first.value().as_element() {
		Some(element) if &*element.name.local == "html" => first.id(),
		_ => root_id,
	}
}

fn normalized_classes(attrs: &[(String, String)]) -> Vec<String> {
	let raw = attrs
		.iter()
		.find(|(k, _)| k == "class")
		.map(|(_, v)| v.as_str())
		.unwrap_or("");
	let mut classes: Vec<String> = Vec::new();
	for name in raw.split_whitespace() {
		if !classes.iter().any(|c| c == name) {
			classes.push(name.to_string());
		}
	}
	classes
}

fn set_class_attr(attrs: &mut Vec<(String, String)>, classes: Vec<String>) {
	let value = classes.join(" ");
	if let Some(existing) = attrs.iter_mut().find(|(k, _)| k == "class") {
		existing.1 = value;
	} else {
		attrs.push(("class".to_string(), value));
	}
}

/// jsoup/SwiftSoup attribute lookup is case-insensitive; html5ever only guarantees that
/// parsed attribute names are lowercase, and set_attr can write uppercase names, so
/// matching is uniformly done on the lookup side
fn find_attr<'a>(element: &'a scraper::node::Element, name: &str) -> Option<&'a str> {
	element
		.attrs()
		.find(|(key, _)| key.eq_ignore_ascii_case(name))
		.map(|(_, value)| value)
}

impl HtmlElement {
	pub fn select(&self, selector: &Selector) -> Option<HtmlElementList> {
		let html = self.0.html.borrow();
		let node = html.tree.get(self.0.id)?;
		let element = ElementRef::wrap(node)?;

		let elements: Vec<HtmlElement> = element
			.select_with_root(selector)
			.map(|element| self.child(element.id()))
			.collect();

		Some(HtmlElementList(elements))
	}

	/// Descendants only, excluding the element itself (the scope of the remaining selector in :contains split evaluation)
	pub fn select_descendants(&self, selector: &Selector) -> HtmlElementList {
		let html = self.0.html.borrow();
		let Some(node) = html.tree.get(self.0.id) else {
			return HtmlElementList(Vec::new());
		};
		let Some(element) = ElementRef::wrap(node) else {
			return HtmlElementList(Vec::new());
		};
		HtmlElementList(
			element
				.select(selector)
				.map(|element| self.child(element.id()))
				.collect(),
		)
	}

	pub fn attr(&self, name: &str) -> Option<String> {
		let has_abs_prefix = name.starts_with("abs:");
		let name = if has_abs_prefix { &name[4..] } else { name };
		let attr = {
			let html = self.0.html.borrow();
			let node = html.tree.get(self.0.id)?;
			let element = ElementRef::wrap(node)?;
			find_attr(element.value(), name).map(|value| value.to_string())
		};
		if has_abs_prefix {
			if let Some(base_uri) = self.0.base_uri.as_ref() {
				attr.as_ref()
					// if the attribute is already a url, return it
					.and_then(|value| Url::parse(value).ok())
					.map(|url| url.to_string())
					.or_else(|| {
						// otherwise, try to join it with the base uri
						attr.as_ref()
							.and_then(|value| base_uri.join(value.as_str()).ok())
							.map(|value| value.to_string())
					})
			} else {
				attr
			}
		} else {
			attr
		}
	}

	/// trimmed=true matches jsoup text(): normalize + trim; trimmed=false is aidoku
	/// untrimmed_text: text nodes concatenated verbatim, no trim, but block-level
	/// separators and the script/style exclusion still apply (vendor doc "Notices from
	/// Element::text apply")
	pub fn text(&self, trimmed: bool) -> Option<String> {
		let html = self.0.html.borrow();
		let element = ElementRef::wrap(html.tree.get(self.0.id)?)?;
		let text = collect_text(element, trimmed);
		if trimmed {
			Some(jsoup_trim(&text).to_string())
		} else {
			Some(text)
		}
	}

	pub fn html(&self) -> Option<String> {
		let html = self.0.html.borrow();
		let node = html.tree.get(self.0.id)?;
		let element = ElementRef::wrap(node)?;
		Some(element.inner_html())
	}

	pub fn outer_html(&self) -> Option<String> {
		let html = self.0.html.borrow();
		let node = html.tree.get(self.0.id)?;
		let element = ElementRef::wrap(node)?;
		Some(element.html())
	}

	pub fn parent(&self) -> Option<HtmlElement> {
		let html = self.0.html.borrow();
		let node = html.tree.get(self.0.id)?;
		let element = ElementRef::wrap(node)?;
		element.parent().map(|element| self.child(element.id()))
	}

	pub fn children(&self) -> Option<HtmlElementList> {
		let html = self.0.html.borrow();
		let node = html.tree.get(self.0.id)?;
		let element = ElementRef::wrap(node)?;
		Some(HtmlElementList(
			element
				.child_elements()
				.map(|element| self.child(element.id()))
				.collect::<Vec<HtmlElement>>(),
		))
	}

	/// jsoup siblingElements(): all element children of the parent excluding self, in document order
	pub fn siblings(&self) -> Option<HtmlElementList> {
		let html = self.0.html.borrow();
		let node = html.tree.get(self.0.id)?;
		ElementRef::wrap(node)?;
		let Some(parent) = node.parent() else {
			return Some(HtmlElementList(Vec::new()));
		};
		Some(HtmlElementList(
			parent
				.children()
				.filter(|sibling| sibling.id() != self.0.id)
				.filter_map(ElementRef::wrap)
				.map(|sibling| self.child(sibling.id()))
				.collect::<Vec<HtmlElement>>(),
		))
	}

	/// jsoup nextElementSibling(): walk the sibling chain to the first element node, skipping text/comments
	pub fn next_sibling(&self) -> Option<HtmlElement> {
		let html = self.0.html.borrow();
		let node = html.tree.get(self.0.id)?;
		let element = ElementRef::wrap(node)?;
		let sibling = element.next_siblings().find_map(ElementRef::wrap)?;
		Some(self.child(sibling.id()))
	}

	/// jsoup previousElementSibling(): walk the sibling chain backwards to the first element node
	pub fn prev_sibling(&self) -> Option<HtmlElement> {
		let html = self.0.html.borrow();
		let node = html.tree.get(self.0.id)?;
		let element = ElementRef::wrap(node)?;
		let sibling = element.prev_siblings().find_map(ElementRef::wrap)?;
		Some(self.child(sibling.id()))
	}

	/// jsoup ownText(): concatenates only direct text-node children, with the same
	/// normalization as text(); a direct <br> contributes one space; script/style content
	/// is data and does not count as own text
	pub fn own_text(&self) -> Option<String> {
		let html = self.0.html.borrow();
		let element = ElementRef::wrap(html.tree.get(self.0.id)?)?;
		let is_data_element = matches!(element.value().name(), "script" | "style");
		let mut accum = String::new();
		for child in element.children() {
			match child.value() {
				Node::Text(text) if !is_data_element => {
					append_normalised_text(&mut accum, child, text.deref())
				}
				Node::Element(child_element)
					if child_element.name() == "br" && !accum.ends_with(' ') =>
				{
					accum.push(' ');
				}
				_ => {}
			}
		}
		Some(jsoup_trim(&accum).to_string())
	}

	/// In jsoup only script/style content counts as a DataNode; html5ever stores it
	/// uniformly as text nodes, and other elements get an empty string per jsoup semantics
	pub fn data(&self) -> Option<String> {
		let html = self.0.html.borrow();
		let node = html.tree.get(self.0.id)?;
		let element = ElementRef::wrap(node)?;
		if !matches!(element.value().name(), "script" | "style") {
			return Some(String::new());
		}
		Some(element.text().collect())
	}

	/// SwiftSoup id() returns "" when absent (the WasmHtml host stores the empty string as-is; the client sees Some(""))
	pub fn id(&self) -> Option<String> {
		let html = self.0.html.borrow();
		let node = html.tree.get(self.0.id)?;
		let element = ElementRef::wrap(node)?;
		Some(find_attr(element.value(), "id").unwrap_or("").to_string())
	}

	pub fn tag_name(&self) -> Option<String> {
		let html = self.0.html.borrow();
		let node = html.tree.get(self.0.id)?;
		let element = ElementRef::wrap(node)?;
		Some(element.value().name().to_string())
	}

	/// jsoup/SwiftSoup className() is the literal class attribute value (trimmed at both ends), "" when absent
	pub fn class_name(&self) -> Option<String> {
		let html = self.0.html.borrow();
		let node = html.tree.get(self.0.id)?;
		let element = ElementRef::wrap(node)?;
		Some(find_attr(element.value(), "class").unwrap_or("").trim().to_string())
	}

	pub fn has_class(&self, class: &str) -> bool {
		let html = self.0.html.borrow();
		let Some(node) = html.tree.get(self.0.id) else {
			return false;
		};
		let Some(element) = ElementRef::wrap(node) else {
			return false;
		};
		element
			.value()
			.has_class(class, CaseSensitivity::AsciiCaseInsensitive)
	}

	pub fn has_attr(&self, name: &str) -> bool {
		let html = self.0.html.borrow();
		let Some(node) = html.tree.get(self.0.id) else {
			return false;
		};
		let Some(element) = ElementRef::wrap(node) else {
			return false;
		};
		find_attr(element.value(), name).is_some()
	}

	pub fn has_any_attribute(&self) -> bool {
		let html = self.0.html.borrow();
		let Some(node) = html.tree.get(self.0.id) else {
			return false;
		};
		let Some(element) = ElementRef::wrap(node) else {
			return false;
		};
		element.value().attrs().next().is_some()
	}

	fn child(&self, id: NodeId) -> HtmlElement {
		HtmlElement(self.child_node(id))
	}

	fn child_node(&self, id: NodeId) -> HtmlNode {
		HtmlNode {
			html: self.0.html.clone(),
			base_uri: self.0.base_uri.clone(),
			id,
		}
	}
}

pub enum ConversionError {
	NotElement,
}

impl TryFrom<HtmlNode> for HtmlElement {
	type Error = ConversionError;

	fn try_from(value: HtmlNode) -> Result<Self, Self::Error> {
		if value.is_element() {
			Ok(Self(value))
		} else {
			Err(ConversionError::NotElement)
		}
	}
}

impl HtmlElementList {
	pub fn attr(&self, name: &str) -> Option<String> {
		self.0
			.iter()
			.filter_map(|element| element.attr(name))
			.next()
	}

	pub fn text(&self, trimmed: bool) -> Option<String> {
		joined(self.0.iter().filter_map(|element| element.text(trimmed)), " ")
	}

	pub fn html(&self) -> Option<String> {
		joined(self.0.iter().filter_map(|element| element.html()), "\n")
	}

	pub fn outer_html(&self) -> Option<String> {
		joined(self.0.iter().filter_map(|element| element.outer_html()), "\n")
	}
}

pub enum QueryRoot<'a> {
	Document(&'a HtmlDocument),
	Element(&'a HtmlElement),
	List(&'a HtmlElementList),
	/// Candidate set pinned by a combinator (>/+/~): each element itself must match the next compound segment
	Scope(Vec<HtmlElement>),
}

/// The longest selectors are some hundred letters. Every step of one is a call in the one before it
const QUERY_MAX: usize = 8 * 1024;

/// String-form selector entry point, with extra support for SwiftSoup-family non-standard
/// pseudo-classes: :contains/:containsOwn/:matches/:matchesOwn/:lt/:gt/:eq/[*]/[^prefix],
/// plus their :not-wrapped forms and :has with extension content.
/// Evaluation advances by "compound segment + combinator": a combinator opens a new scope
/// (> takes only direct children, +/~ only siblings), and the remainder of the same
/// compound applies to the candidate element itself; top-level comma branches are unioned
/// per jsoup semantics (document order, deduped). When :has/:not content contains no
/// extension pseudo-classes, the whole query is handed to Selector::parse (the selectors
/// crate natively supports CSS4 relative selectors)
pub fn select_str(root: QueryRoot, query: &str) -> Result<HtmlElementList, ()> {
	if query.len() > QUERY_MAX || selector_too_deep(query) {
		return Err(());
	}
	select_str_impl(root, query, true)
}

fn select_str_impl(root: QueryRoot, query: &str, include_root: bool) -> Result<HtmlElementList, ()> {
	if split_extension(query).is_none() {
		return Ok(HtmlElementList(select_css(&root, query, include_root)?));
	}
	let branches = split_top_level_commas(query);
	if branches.iter().any(|branch| branch.is_empty()) {
		return Err(());
	}
	let mut out = Vec::new();
	for branch in &branches {
		found(&mut out, eval(&root, branch, include_root)?)?;
	}
	if branches.len() > 1 {
		sort_dedup_document_order(&mut out);
	}
	Ok(HtmlElementList(out))
}

/// Single-branch evaluation: split off the leading compound to match candidates, then advance the scope recursively along combinators
fn eval(root: &QueryRoot, query: &str, include_root: bool) -> Result<Vec<HtmlElement>, ()> {
	let (head, continuation) = split_head(query);
	let candidates = match_compound(root, head, include_root)?;
	apply_continuation(candidates, continuation)
}

/// Match a compound selector (no top-level combinator): under Scope the element itself
/// must match; for other roots, include_root decides whether the element itself
/// participates
fn match_compound(root: &QueryRoot, compound: &str, include_root: bool) -> Result<Vec<HtmlElement>, ()> {
	let compound = compound.trim();
	if let QueryRoot::Scope(scope) = root {
		let mut out = Vec::new();
		for element in scope {
			if matches_self(element, compound)? {
				out.push(element.clone());
			}
		}
		return Ok(out);
	}
	if let Some(split) = split_extension(compound) {
		let prefix = split.prefix.trim();
		let prefix = if prefix.is_empty() { "*" } else { prefix };
		let base = match_compound(root, prefix, include_root)?;
		let rest = split.suffix.trim();
		let mut out = Vec::new();
		for element in base {
			if stopped() {
				return Err(());
			}
			if matches_extension(&element, &split.filter)?
				&& (rest.is_empty() || matches_self(&element, rest)?)
			{
				out.push(element);
			}
		}
		return Ok(out);
	}
	select_css(root, compound, include_root)
}

/// Match the remainder of the same compound against the candidate element itself (extension pseudo-classes are consumed segment by segment; pure CSS segments go to the selectors crate)
fn matches_self(element: &HtmlElement, compound: &str) -> Result<bool, ()> {
	if let Some(split) = split_extension(compound) {
		let prefix = split.prefix.trim();
		if !prefix.is_empty() {
			let selector = Selector::parse(prefix).map_err(|_| ())?;
			if !element_matches(element, &selector) {
				return Ok(false);
			}
		}
		if !matches_extension(element, &split.filter)? {
			return Ok(false);
		}
		let rest = split.suffix.trim();
		return if rest.is_empty() { Ok(true) } else { matches_self(element, rest) };
	}
	let selector = Selector::parse(compound).map_err(|_| ())?;
	Ok(element_matches(element, &selector))
}

fn apply_continuation(candidates: Vec<HtmlElement>, continuation: &str) -> Result<Vec<HtmlElement>, ()> {
	let trimmed = continuation.trim_start();
	if trimmed.is_empty() {
		return Ok(candidates);
	}
	let rest = match trimmed.as_bytes()[0] {
		b'>' => return apply_scope(candidates, Scope::Children, trimmed[1..].trim()),
		b'+' => return apply_scope(candidates, Scope::NextSibling, trimmed[1..].trim()),
		b'~' => return apply_scope(candidates, Scope::LaterSiblings, trimmed[1..].trim()),
		_ => trimmed,
	};
	if rest.is_empty() {
		return Err(());
	}
	let mut out = Vec::new();
	for element in &candidates {
		found(&mut out, eval(&QueryRoot::Element(element), rest, false)?)?;
	}
	Ok(out)
}

enum Scope {
	Children,
	NextSibling,
	LaterSiblings,
}

fn apply_scope(candidates: Vec<HtmlElement>, scope: Scope, rest: &str) -> Result<Vec<HtmlElement>, ()> {
	if rest.is_empty() {
		// A dangling combinator (e.g. `p:contains(x) +`) is treated as an invalid query
		return Err(());
	}
	let elements: Vec<HtmlElement> = match scope {
		Scope::Children => {
			let mut children = Vec::new();
			found(&mut children, candidates.iter().flat_map(element_children))?;
			children
		}
		Scope::NextSibling => candidates.iter().filter_map(next_element_sibling).collect(),
		Scope::LaterSiblings => {
			// The following-sibling sets of multiple candidates overlap each other
			let mut seen = std::collections::HashSet::new();
			let mut siblings = Vec::new();
			for candidate in &candidates {
				let more = following_element_siblings(candidate).into_iter();
				found(&mut siblings, more.filter(|element| seen.insert(element.0.id)))?;
			}
			siblings
		}
	};
	eval(&QueryRoot::Scope(elements), rest, true)
}

fn select_css(root: &QueryRoot, query: &str, include_root: bool) -> Result<Vec<HtmlElement>, ()> {
	let selector = Selector::parse(query).map_err(|_| ())?;
	let elements = match root {
		QueryRoot::Document(doc) => doc.select(&selector).0,
		QueryRoot::Element(element) => {
			if include_root {
				element
					.select(&selector)
					.unwrap_or_else(|| HtmlElementList(Vec::new()))
					.0
			} else {
				element.select_descendants(&selector).0
			}
		}
		QueryRoot::List(list) => {
			let mut out = Vec::new();
			for element in &list.0 {
				if include_root {
					found(&mut out, element.select(&selector).map(|l| l.0).unwrap_or_default())?;
				} else {
					found(&mut out, element.select_descendants(&selector).0)?;
				}
			}
			out
		}
		QueryRoot::Scope(scope) => scope
			.iter()
			.filter(|element| element_matches(element, &selector))
			.cloned()
			.collect(),
	};
	Ok(elements)
}

enum ExtensionFilter {
	Contains { needle: String, own: bool, negate: bool },
	Matches { pattern: Regex, own: bool, negate: bool },
	Has { selectors: Vec<String>, negate: bool },
	AttrWildcard { negate: bool },
	AttrPrefix { prefix: String, negate: bool },
	Index { kind: IndexKind, n: usize, negate: bool },
}

#[derive(Clone, Copy)]
enum IndexKind {
	Lt,
	Gt,
	Eq,
}

struct ExtensionSplit {
	prefix: String,
	filter: ExtensionFilter,
	suffix: String,
}

#[derive(Clone, Copy)]
enum MarkerKind {
	Contains { own: bool, negate: bool },
	Matches { own: bool, negate: bool },
	Has { negate: bool },
	Index { kind: IndexKind, negate: bool },
	AttrWildcard { negate: bool },
	AttrPrefix { negate: bool },
}

enum MarkerOutcome {
	Split(ExtensionSplit),
	/// Not a marker (or the :has content needs no interception); keep scanning from the given position
	Skip(usize),
	Invalid,
}

/// Split out the first pseudo-class marker that scraper does not support, aware of
/// quotes/parens/attributes/escapes (a `:has(` inside quotes does not count). When
/// :has/:not(:has) content contains no extension pseudo-classes, skip the whole group
/// without intercepting; when a marker is found but its parens do not close, return None
/// so the outer layer falls back to Selector::parse and reports an invalid query
fn split_extension(query: &str) -> Option<ExtensionSplit> {
	const MARKERS: &[(&str, MarkerKind)] = &[
		(":not(:containsOwn(", MarkerKind::Contains { own: true, negate: true }),
		(":not(:contains(", MarkerKind::Contains { own: false, negate: true }),
		(":not(:matchesOwn(", MarkerKind::Matches { own: true, negate: true }),
		(":not(:matches(", MarkerKind::Matches { own: false, negate: true }),
		(":not(:has(", MarkerKind::Has { negate: true }),
		(":not(:lt(", MarkerKind::Index { kind: IndexKind::Lt, negate: true }),
		(":not(:gt(", MarkerKind::Index { kind: IndexKind::Gt, negate: true }),
		(":not(:eq(", MarkerKind::Index { kind: IndexKind::Eq, negate: true }),
		(":not([^", MarkerKind::AttrPrefix { negate: true }),
		(":not([*])", MarkerKind::AttrWildcard { negate: true }),
		(":containsOwn(", MarkerKind::Contains { own: true, negate: false }),
		(":contains(", MarkerKind::Contains { own: false, negate: false }),
		(":matchesOwn(", MarkerKind::Matches { own: true, negate: false }),
		(":matches(", MarkerKind::Matches { own: false, negate: false }),
		(":has(", MarkerKind::Has { negate: false }),
		(":lt(", MarkerKind::Index { kind: IndexKind::Lt, negate: false }),
		(":gt(", MarkerKind::Index { kind: IndexKind::Gt, negate: false }),
		(":eq(", MarkerKind::Index { kind: IndexKind::Eq, negate: false }),
		("[^", MarkerKind::AttrPrefix { negate: false }),
		("[*]", MarkerKind::AttrWildcard { negate: false }),
	];
	let mut quote: Option<char> = None;
	let mut paren = 0u32;
	let mut bracket = 0u32;
	let mut i = 0;
	while i < query.len() {
		let c = query[i..].chars().next()?;
		if quote.is_none() && paren == 0 && bracket == 0
			&& let Some((marker, kind)) = MARKERS.iter().find(|(m, _)| query[i..].starts_with(m))
		{
			match parse_extension_at(query, i, marker, kind) {
				MarkerOutcome::Split(split) => return Some(split),
				MarkerOutcome::Skip(end) => {
					i = end;
					continue;
				}
				MarkerOutcome::Invalid => return None,
			}
		}
		match quote {
			Some(q) if c == q => quote = None,
			Some(_) => {}
			None if c == '\'' || c == '"' => quote = Some(c),
			None if c == '(' => paren += 1,
			None if c == '[' => bracket += 1,
			None if c == ')' => paren = paren.saturating_sub(1),
			None if c == ']' => bracket = bracket.saturating_sub(1),
			None => {}
		}
		i += c.len_utf8();
		if c == '\\' && i < query.len() {
			// The character after an escape does not participate in quote/paren/marker detection
			i += query[i..].chars().next().map_or(0, char::len_utf8);
		}
	}
	None
}

fn parse_extension_at(query: &str, index: usize, marker: &str, kind: &MarkerKind) -> MarkerOutcome {
	let prefix = query[..index].to_string();
	if let MarkerKind::AttrPrefix { negate } = kind {
		let content_start = index + marker.len();
		let Some(close) = find_bracket_close(query, content_start) else {
			return MarkerOutcome::Invalid;
		};
		let content = query[content_start..close].trim();
		let after = close + 1;
		let suffix = if *negate {
			// :not([^prefix]) must end with a closing paren, otherwise the [:not( wraps something else
			if query[after..].starts_with(')') {
				&query[after + 1..]
			} else {
				return MarkerOutcome::Skip(index + 1);
			}
		} else {
			&query[after..]
		};
		if content.is_empty() {
			return MarkerOutcome::Invalid;
		}
		return MarkerOutcome::Split(ExtensionSplit {
			prefix,
			filter: ExtensionFilter::AttrPrefix { prefix: content.to_string(), negate: *negate },
			suffix: suffix.to_string(),
		});
	}
	if let MarkerKind::AttrWildcard { negate } = kind {
		return MarkerOutcome::Split(ExtensionSplit {
			prefix,
			filter: ExtensionFilter::AttrWildcard { negate: *negate },
			suffix: query[index + marker.len()..].to_string(),
		});
	}
	let extra_depth = u8::from(matches!(
		kind,
		MarkerKind::Contains { negate: true, .. }
			| MarkerKind::Matches { negate: true, .. }
			| MarkerKind::Has { negate: true }
			| MarkerKind::Index { negate: true, .. }
	));
	let Some((content, suffix)) = take_paren_content(query, index + marker.len(), extra_depth) else {
		return MarkerOutcome::Invalid;
	};
	match kind {
		MarkerKind::Contains { own, negate } => MarkerOutcome::Split(ExtensionSplit {
			prefix,
			filter: ExtensionFilter::Contains {
				needle: unescape_needle(&unquote(content.trim())),
				own: *own,
				negate: *negate,
			},
			suffix,
		}),
		MarkerKind::Matches { own, negate } => match Regex::new(content.trim()) {
			Ok(pattern) => MarkerOutcome::Split(ExtensionSplit {
				prefix,
				filter: ExtensionFilter::Matches { pattern, own: *own, negate: *negate },
				suffix,
			}),
			Err(_) => MarkerOutcome::Invalid,
		},
		MarkerKind::Has { negate } => {
			if split_extension(&content).is_none() {
				return MarkerOutcome::Skip(query.len() - suffix.len());
			}
			let selectors = split_top_level_commas(&content);
			if selectors.iter().any(|s| s.is_empty()) {
				return MarkerOutcome::Invalid;
			}
			MarkerOutcome::Split(ExtensionSplit {
				prefix,
				filter: ExtensionFilter::Has { selectors, negate: *negate },
				suffix,
			})
		}
		MarkerKind::Index { kind, negate } => match content.trim().parse::<usize>() {
			Ok(n) => MarkerOutcome::Split(ExtensionSplit {
				prefix,
				filter: ExtensionFilter::Index { kind: *kind, n, negate: *negate },
				suffix,
			}),
			Err(_) => MarkerOutcome::Invalid,
		},
		MarkerKind::AttrWildcard { .. } | MarkerKind::AttrPrefix { .. } => unreachable!(),
	}
}

/// Split at the first top-level combinator (whitespace/>/+/~), aware of
/// quotes/parens/attributes/escapes. Returns (leading compound, rest starting at the combinator)
fn split_head(query: &str) -> (&str, &str) {
	let mut quote: Option<char> = None;
	let mut paren = 0u32;
	let mut bracket = 0u32;
	let mut chars = query.char_indices().peekable();
	while let Some((i, c)) = chars.next() {
		match quote {
			Some(_) if c == '\\' => {
				chars.next();
			}
			Some(q) if c == q => quote = None,
			Some(_) => {}
			None if c == '\\' => {
				chars.next();
			}
			None if c == '\'' || c == '"' => quote = Some(c),
			None if c == '(' => paren += 1,
			None if c == '[' => bracket += 1,
			None if c == ')' => paren = paren.saturating_sub(1),
			None if c == ']' => bracket = bracket.saturating_sub(1),
			None if paren == 0 && bracket == 0 && (matches!(c, '>' | '+' | '~') || c.is_whitespace()) => {
				return (&query[..i], &query[i..]);
			}
			None => {}
		}
	}
	(query, "")
}

/// Scan from start to the balanced closing paren (extra_depth cancels the extra layer
/// wrapped by :not), quote-aware; backslash-escaped characters do not participate in
/// balancing (the \) in `:contains(a\))` is not a close). Returns (content, remaining
/// suffix); when extra_depth>0 the content is cut at the inner close
fn take_paren_content(query: &str, start: usize, extra_depth: u8) -> Option<(String, String)> {
	let rest = &query[start..];
	let mut quote: Option<char> = None;
	let mut depth = u32::from(extra_depth);
	let mut inner_end = None;
	let mut chars = rest.char_indices().peekable();
	while let Some((i, c)) = chars.next() {
		match quote {
			Some(_) if c == '\\' => {
				chars.next();
			}
			Some(q) if c == q => quote = None,
			Some(_) => {}
			None if c == '\\' => {
				chars.next();
			}
			None if c == '\'' || c == '"' => quote = Some(c),
			None if c == '(' => depth += 1,
			None if c == ')' => {
				if depth == 0 {
					let end = inner_end.unwrap_or(i);
					return Some((rest[..end].to_string(), rest[i + 1..].to_string()));
				}
				depth -= 1;
				if depth == 0 && extra_depth > 0 {
					inner_end = Some(i);
				}
			}
			None => {}
		}
	}
	None
}

/// Closing-bracket position of the `[^prefix]` attribute selector, quote/escape aware
fn find_bracket_close(query: &str, start: usize) -> Option<usize> {
	let rest = &query[start..];
	let mut quote: Option<char> = None;
	let mut chars = rest.char_indices().peekable();
	while let Some((i, c)) = chars.next() {
		match quote {
			Some(_) if c == '\\' => {
				chars.next();
			}
			Some(q) if c == q => quote = None,
			Some(_) => {}
			None if c == '\\' => {
				chars.next();
			}
			None if c == '\'' || c == '"' => quote = Some(c),
			None if c == ']' => return Some(start + i),
			None => {}
		}
	}
	None
}

fn split_top_level_commas(text: &str) -> Vec<String> {
	let mut out = Vec::new();
	let mut quote: Option<char> = None;
	let mut paren = 0u32;
	let mut bracket = 0u32;
	let mut start = 0;
	let mut chars = text.char_indices().peekable();
	while let Some((i, c)) = chars.next() {
		match quote {
			Some(_) if c == '\\' => {
				chars.next();
			}
			Some(q) if c == q => quote = None,
			Some(_) => {}
			None if c == '\\' => {
				chars.next();
			}
			None if c == '\'' || c == '"' => quote = Some(c),
			None if c == '(' => paren += 1,
			None if c == '[' => bracket += 1,
			None if c == ')' => paren = paren.saturating_sub(1),
			None if c == ']' => bracket = bracket.saturating_sub(1),
			None if c == ',' && paren == 0 && bracket == 0 => {
				out.push(text[start..i].trim().to_string());
				start = i + 1;
			}
			None => {}
		}
	}
	out.push(text[start..].trim().to_string());
	out
}

fn unquote(raw: &str) -> String {
	if raw.len() >= 2
		&& ((raw.starts_with('"') && raw.ends_with('"'))
			|| (raw.starts_with('\'') && raw.ends_with('\'')))
	{
		raw[1..raw.len() - 1].to_string()
	} else {
		raw.to_string()
	}
}

/// jsoup TokenQueue.unescape: a backslash escapes only the single character right after it
fn unescape_needle(raw: &str) -> String {
	let mut out = String::with_capacity(raw.len());
	let mut chars = raw.chars();
	while let Some(c) = chars.next() {
		if c == '\\' {
			match chars.next() {
				Some(escaped) => out.push(escaped),
				None => out.push('\\'),
			}
		} else {
			out.push(c);
		}
	}
	out
}

fn matches_extension(element: &HtmlElement, filter: &ExtensionFilter) -> Result<bool, ()> {
	Ok(match filter {
		ExtensionFilter::Contains { needle, own, negate } => {
			contains_text(element, needle, *own) != *negate
		}
		ExtensionFilter::Matches { pattern, own, negate } => {
			// jsoup :matches runs against normalized text()/ownText(), find semantics, case-sensitive by default
			let text = if *own { element.own_text() } else { element.text(true) };
			text.is_some_and(|text| pattern.is_match(&text)) != *negate
		}
		ExtensionFilter::AttrWildcard { negate } => element.has_any_attribute() != *negate,
		ExtensionFilter::AttrPrefix { prefix, negate } => {
			has_attr_prefix(element, prefix) != *negate
		}
		ExtensionFilter::Index { kind, n, negate } => {
			let index = element_sibling_index(element);
			let hit = match kind {
				IndexKind::Lt => index < *n,
				IndexKind::Gt => index > *n,
				IndexKind::Eq => index == *n,
			};
			hit != *negate
		}
		ExtensionFilter::Has { selectors, negate } => {
			// jsoup :has is a descendant-relative selector (excludes self); sub-selectors may nest extension pseudo-classes again
			let mut found = false;
			for sub in selectors {
				if !select_str_impl(QueryRoot::Element(element), sub, false)?.0.is_empty() {
					found = true;
					break;
				}
			}
			found != *negate
		}
	})
}

/// SwiftSoup :contains matches against subtree-normalized text, case-insensitively, after whitespace collapsing
fn contains_text(element: &HtmlElement, needle: &str, own: bool) -> bool {
	let text = if own {
		element.own_text()
	} else {
		element.text(true)
	};
	let Some(text) = text else { return false };
	normalize_whitespace(&text).contains(&normalize_whitespace(needle))
}

fn normalize_whitespace(text: &str) -> String {
	text.split_whitespace()
		.collect::<Vec<_>>()
		.join(" ")
		.to_lowercase()
}

/// SwiftSoup blockTags: text() separation only applies to block-level elements and <br>;
/// unlisted tags (including custom tags) are treated as inline
const BLOCK_TAGS: &[&str] = &[
	"html", "head", "body", "frameset", "script", "noscript", "style", "meta", "link", "title",
	"frame", "noframes", "noembed", "section", "nav", "aside", "hgroup", "header", "footer", "p",
	"h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "pre", "listing", "div", "blockquote", "hr",
	"address", "figure", "figcaption", "form", "fieldset", "center", "dir", "applet", "marquee",
	"ins", "del", "s", "dl", "dt", "dd", "li", "table", "caption", "thead", "tfoot", "tbody",
	"colgroup", "col", "tr", "th", "td", "video", "audio", "canvas", "details", "menu", "plaintext",
	"template", "article", "main", "svg", "math",
];

/// SwiftSoup preserveWhitespaceTags: text inside the subtree is preserved verbatim, not collapsed
const PRESERVE_WHITESPACE_TAGS: &[&str] = &["pre", "plaintext", "title", "textarea"];

/// jsoup StringUtil.isActuallyWhitespace: \xA0 counts as whitespace, U+3000 does not —
/// narrower than char::is_whitespace; the ideographic space in CJK text must be preserved
fn is_text_whitespace(c: char) -> bool {
	matches!(c, ' ' | '\t' | '\n' | '\x0C' | '\r' | '\u{A0}')
}

/// jsoup StringUtil.isInvisibleChar: zero-width space and soft hyphen do not enter text()
fn is_invisible_char(c: char) -> bool {
	matches!(c, '\u{200B}' | '\u{AD}')
}

/// java String.trim() semantics: strips only chars <= U+0020, not Unicode whitespace
fn jsoup_trim(text: &str) -> &str {
	text.trim_matches(|c: char| c <= '\u{20}')
}

/// jsoup Element.preserveWhitespace: look up at most 6 levels from the parent element for
/// pre-family tags (ego-tree's ancestors start at the parent, excluding self)
fn preserve_whitespace(node: ego_tree::NodeRef<'_, Node>) -> bool {
	node.ancestors()
		.take(6)
		.filter_map(|ancestor| ancestor.value().as_element())
		.any(|element| PRESERVE_WHITESPACE_TAGS.contains(&element.name()))
}

/// jsoup Element.appendNormalisedText: a preserveWhitespace subtree is appended verbatim,
/// otherwise runs of whitespace collapse to a single space; leading whitespace is stripped
/// when accum is empty or already ends with a space
fn append_normalised_text(accum: &mut String, node: ego_tree::NodeRef<'_, Node>, text: &str) {
	if preserve_whitespace(node) {
		accum.push_str(text);
		return;
	}
	let strip_leading = accum.is_empty() || accum.ends_with(' ');
	let mut last_was_white = false;
	let mut reached_non_white = false;
	for c in text.chars() {
		if is_text_whitespace(c) {
			if (strip_leading && !reached_non_white) || last_was_white {
				continue;
			}
			accum.push(' ');
			last_was_white = true;
		} else if !is_invisible_char(c) {
			accum.push(c);
			last_was_white = false;
			reached_non_white = true;
		}
	}
}

/// SwiftSoup text() traversal: preorder over the subtree; when a block-level/br element
/// is reached, one space is appended if accum does not end with one (SwiftSoup has no
/// jsoup tail separator — <div>a</div>b yields "ab"); script/style content is a DataNode
/// in jsoup and never enters text, while html5ever stores it as text nodes, so the whole
/// subtree is skipped; with normalize=false text nodes are appended verbatim (aidoku
/// untrimmed_text)
fn collect_text(element: ElementRef<'_>, normalize: bool) -> String {
	let mut accum = String::new();
	let mut stack = vec![*element];
	while let Some(node) = stack.pop() {
		match node.value() {
			Node::Text(text) => {
				if normalize {
					append_normalised_text(&mut accum, node, text.deref());
				} else {
					accum.push_str(text.deref());
				}
				continue;
			}
			Node::Element(element) => {
				if !accum.is_empty()
					&& (BLOCK_TAGS.contains(&element.name()) || element.name() == "br")
					&& !accum.ends_with(' ')
				{
					accum.push(' ');
				}
				if matches!(element.name(), "script" | "style") {
					continue;
				}
			}
			_ => {}
		}
		stack.extend(node.children().rev());
	}
	accum
}

fn element_matches(element: &HtmlElement, selector: &Selector) -> bool {
	let html = element.0.html.borrow();
	let Some(node) = html.tree.get(element.0.id) else {
		return false;
	};
	let Some(element_ref) = ElementRef::wrap(node) else {
		return false;
	};
	selector.matches(&element_ref)
}

fn element_children(element: &HtmlElement) -> Vec<HtmlElement> {
	element.children().map(|list| list.0).unwrap_or_default()
}

/// CSS sibling combinators only hold between elements; text/comment nodes must be skipped
fn next_element_sibling(element: &HtmlElement) -> Option<HtmlElement> {
	let html = element.0.html.borrow();
	let node = html.tree.get(element.0.id)?;
	let sibling = node.next_siblings().find_map(ElementRef::wrap)?;
	Some(element.child(sibling.id()))
}

fn following_element_siblings(element: &HtmlElement) -> Vec<HtmlElement> {
	let html = element.0.html.borrow();
	let Some(node) = html.tree.get(element.0.id) else {
		return Vec::new();
	};
	node.next_siblings()
		.filter_map(ElementRef::wrap)
		.map(|sibling| element.child(sibling.id()))
		.collect()
}

fn has_attr_prefix(element: &HtmlElement, prefix: &str) -> bool {
	let html = element.0.html.borrow();
	let Some(node) = html.tree.get(element.0.id) else {
		return false;
	};
	let Some(element_ref) = ElementRef::wrap(node) else {
		return false;
	};
	element_ref.value().attrs().any(|(k, _)| k.starts_with(prefix))
}

/// jsoup elementSiblingIndex: 0-based index among sibling elements; non-element nodes do not count
fn element_sibling_index(element: &HtmlElement) -> usize {
	let html = element.0.html.borrow();
	let Some(node) = html.tree.get(element.0.id) else {
		return usize::MAX;
	};
	node.prev_siblings()
		.filter(|sibling| sibling.value().is_element())
		.count()
}

/// jsoup comma-list semantics: union in document order, deduped
fn sort_dedup_document_order(elements: &mut Vec<HtmlElement>) {
	let Some(html) = elements.first().map(|element| element.0.html.clone()) else {
		return;
	};
	let html = html.borrow();
	let mut order = std::collections::HashMap::new();
	for (index, node) in html.tree.root().descendants().enumerate() {
		order.insert(node.id(), index);
	}
	elements.sort_by_key(|element| order.get(&element.0.id).copied().unwrap_or(usize::MAX));
	elements.dedup_by_key(|element| element.0.id);
}

pub trait SelectWithRoot<'a, 'b> {
	fn select_with_root(&'a self, selector: &'b Selector) -> SelectRoot<'a, 'b>;
}

pub struct SelectRoot<'a, 'b> {
	root: Option<std::iter::Once<ElementRef<'a>>>,
	select_el: Option<scraper::element_ref::Select<'a, 'b>>,
	select_doc: Option<scraper::html::Select<'a, 'b>>,
}

impl<'a> Iterator for SelectRoot<'a, '_> {
	type Item = ElementRef<'a>;

	fn next(&mut self) -> Option<Self::Item> {
		if self.root.is_some() {
			self.root.take().unwrap().next()
		} else if let Some(select) = self.select_el.as_mut() {
			select.next()
		} else if let Some(select) = self.select_doc.as_mut() {
			select.next()
		} else {
			None
		}
	}
}

impl<'a, 'b> SelectWithRoot<'a, 'b> for Html {
	fn select_with_root(&'a self, selector: &'b Selector) -> SelectRoot<'a, 'b> {
		let root_el = self.tree.root();

		let root = if let Some(element) = ElementRef::wrap(root_el)
			&& selector.matches(&element)
		{
			Some(std::iter::once(element))
		} else {
			None
		};

		let select = self.select(selector);

		SelectRoot {
			root,
			select_el: None,
			select_doc: Some(select),
		}
	}
}

impl<'a, 'b> SelectWithRoot<'a, 'b> for ElementRef<'a> {
	fn select_with_root(&'a self, selector: &'b Selector) -> SelectRoot<'a, 'b> {
		let root = if selector.matches(self) {
			Some(std::iter::once(*self))
		} else {
			None
		};

		let select = self.select(selector);

		SelectRoot {
			root,
			select_el: Some(select),
			select_doc: None,
		}
	}
}
