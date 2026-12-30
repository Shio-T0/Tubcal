use crate::reach::{Reach, Refused};
use crate::runtime::limits::Limits;
use crate::runtime::rate_limit::RateLimiter;
use crate::runtime::store::{DefaultValue, GlobalStore};
use crate::traits::DefaultsSink;
use crate::{Error, Result};
use reqwest::blocking::Client;
use std::collections::HashMap;
use std::sync::Arc;
use url::Url;

pub struct WasmEnv {
	pub memory: Option<wasmi::Memory>,
	pub limiter: wasmi::StoreLimits,
	pub store: GlobalStore,
	pub defaults: Defaults,
	pub net: NetState,
	pub limits: Limits,
	pub source_key: String,
}

impl WasmEnv {
	pub fn log(&self, message: &str) {
		tracing::debug!(source = %self.source_key, "{message}");
	}
}

/// The only interface between import function bodies and the engine: host state plus guest
/// linear-memory access. host()/mem_* calls inside a function body must not be held across
/// each other (&mut re-entry); take owned data and let go
pub trait Ctx {
	fn host(&mut self) -> &mut WasmEnv;
	fn mem_read(&self, ptr: u32, len: u32) -> Option<Vec<u8>>;
	fn mem_write(&mut self, ptr: u32, bytes: &[u8]) -> bool;

	fn read_u32(&self, ptr: u32) -> Result<u32> {
		let bytes = self.mem_read(ptr, 4);
		Ok(bytes
			.and_then(|b| <[u8; 4]>::try_from(b.as_slice()).ok())
			.map(u32::from_le_bytes)
			.unwrap_or(0))
	}

	fn read_i32s(&self, ptr: u32, len: u32) -> Result<Vec<i32>> {
		if len == 0 {
			return Ok(Vec::new());
		}
		let bytes = self
			.mem_read(ptr, len.checked_mul(4).ok_or_else(|| Error::Instance("memory read out of bounds".into()))?)
			.ok_or_else(|| Error::Instance("memory read out of bounds".into()))?;
		Ok(bytes.as_chunks::<4>().0.iter().map(|c| i32::from_le_bytes(*c)).collect())
	}

	fn read_bytes(&self, ptr: u32, len: u32) -> Result<Vec<u8>> {
		if len == 0 {
			return Ok(Vec::new());
		}
		self.mem_read(ptr, len)
			.ok_or_else(|| Error::Instance("memory read out of bounds".into()))
	}

	fn read_item_bytes(&self, ptr: u32) -> Result<Vec<u8>> {
		let len = self.read_u32(ptr)?;
		if len < 8 {
			return Err(Error::Instance("invalid item header".into()));
		}
		let start = ptr.checked_add(8).ok_or_else(|| Error::Instance("memory read out of bounds".into()))?;
		self.read_bytes(start, len - 8)
	}

	fn read_string(&self, ptr: u32, len: u32) -> Result<String> {
		let bytes = self.read_bytes(ptr, len)?;
		String::from_utf8(bytes).map_err(|_| Error::Utf8)
	}

	fn write_buffer(&mut self, ptr: u32, bytes: &[u8]) -> Result<()> {
		if self.mem_write(ptr, bytes) {
			Ok(())
		} else {
			Err(Error::Instance("memory write out of bounds".into()))
		}
	}

	fn write_i32s(&mut self, ptr: u32, values: &[i32]) -> Result<()> {
		let mut bytes = Vec::with_capacity(values.len() * 4);
		for v in values {
			bytes.extend_from_slice(&v.to_le_bytes());
		}
		self.write_buffer(ptr, &bytes)
	}
}

/// The wasmi-side Ctx implementation: the Caller's memory access and host-state access
/// time-share the same &mut. The memory handle is fetched fresh inside each function
/// body — WasmEnv.memory is still None before instantiation completes
pub(crate) struct WasmiCtx<'a, 'b> {
	caller: &'a mut wasmi::Caller<'b, WasmEnv>,
	memory: wasmi::Memory,
}

impl<'a, 'b> WasmiCtx<'a, 'b> {
	pub(crate) fn new(caller: &'a mut wasmi::Caller<'b, WasmEnv>) -> Self {
		// Every import comes by here: with nobody waiting, the program ends at its next step
		if crate::runtime::stop::stopped() {
			let _ = caller.set_fuel(0);
		}
		let memory = caller
			.data()
			.memory
			.or_else(|| caller.get_export("memory").and_then(wasmi::Extern::into_memory))
			.expect("source exports memory");
		Self { caller, memory }
	}
}

impl Ctx for WasmiCtx<'_, '_> {
	fn host(&mut self) -> &mut WasmEnv {
		self.caller.data_mut()
	}

	fn mem_read(&self, ptr: u32, len: u32) -> Option<Vec<u8>> {
		let data = self.memory.data(&*self.caller);
		let end = ptr.checked_add(len)? as usize;
		Some(data.get(ptr as usize..end)?.to_vec())
	}

	fn mem_write(&mut self, ptr: u32, bytes: &[u8]) -> bool {
		let Some(end) = ptr.checked_add(bytes.len() as u32) else {
			return false;
		};
		let data = self.memory.data_mut(&mut *self.caller);
		let Some(slot) = data.get_mut(ptr as usize..end as usize) else {
			return false;
		};
		slot.copy_from_slice(bytes);
		true
	}
}

/// One value, and all of a source's together: they're kept in the database
const VALUE_MAX: usize = 4 << 20;
const VALUES_MAX: usize = 32 << 20;

pub struct Defaults {
	map: HashMap<String, DefaultValue>,
	size: usize,
	sink: Arc<dyn DefaultsSink>,
	source_key: String,
}

impl Defaults {
	pub fn new(
		map: HashMap<String, DefaultValue>,
		sink: Arc<dyn DefaultsSink>,
		source_key: String,
	) -> Self {
		let size = map.iter().map(|(key, value)| key.len() + value.size()).sum();
		Self { map, size, sink, source_key }
	}

	pub fn get(&self, key: &str) -> Option<&DefaultValue> {
		self.map.get(key)
	}

	/// False when it's more than a source may keep
	pub fn set(&mut self, key: String, value: DefaultValue) -> bool {
		let new = key.len() + value.size();
		let old = self.map.get(&key).map_or(0, |value| key.len() + value.size());
		let size = self.size.saturating_sub(old) + new;
		if new > VALUE_MAX || (size > VALUES_MAX && new > old) {
			return false;
		}
		self.sink.set(&self.source_key, &key, &value);
		self.size = size;
		self.map.insert(key, value);
		true
	}
}

pub struct NetState {
	/// Made at the first request: for the open internet, and for the hosts you typed
	client: Option<Client>,
	own_client: Option<Client>,
	reach: Reach,
	/// The host the last refused request was for, to say why a call failed
	pub refused: Option<Refused>,
	pub user_agent: String,
	pub jar: crate::imports::CookieJar,
	pub rate: RateLimiter,
	/// Accept-Language added when the source does not send one (derived from the source languages, see default_accept_language)
	pub accept_language: String,
}

impl NetState {
	pub fn new(user_agent: String, accept_language: String, jar: crate::imports::CookieJar, reach: Reach) -> Self {
		Self {
			client: None,
			own_client: None,
			reach,
			refused: None,
			user_agent,
			jar,
			rate: RateLimiter::default(),
			accept_language,
		}
	}

	/// The client that may ask this address; none when nobody may
	pub fn client(&mut self, url: &Url) -> Result<Client> {
		if let Err(refused) = self.reach.check(url) {
			let error = Error::Instance(refused.to_string());
			self.refused = Some(refused);
			return Err(error);
		}
		let own = self.reach.has(url);
		let kept = if own { &mut self.own_client } else { &mut self.client };
		if let Some(client) = kept {
			return Ok(client.clone());
		}
		let (resolver, policy) = if own { self.reach.own_doors() } else { Reach::doors() };
		let client = Client::builder()
			.use_rustls_tls()
			.dns_resolver(resolver)
			.redirect(policy)
			.build()
			.map_err(|e| Error::Instance(format!("failed to build http client: {e}")))?;
		Ok(kept.insert(client).clone())
	}
}
