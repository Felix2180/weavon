//! Zero-copy Node.js N-API native addon for Weavon (`weavon.node`).

mod ast_bridge;
mod engine;

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use napi::bindgen_prelude::{
    Array, AsyncTask, Buffer, BufferSlice, ClassInstance, Either, Either3, Function, Object, This,
    Uint8ArraySlice, Unknown,
};
use napi::threadsafe_function::{
    ThreadsafeFunction, ThreadsafeFunctionCallMode, UnknownReturnValue,
};
use napi::{Env, Error, JsValue, Result, Status, Task, ValueType};
use napi_derive::napi;

use weavon_ast::{Pandoc, drop_deep, json};
use weavon_core::{CompatMode, Output, ProgressEvent, ProgressSink};

use crate::ast_bridge::{chunks_to_js, diagnostics_to_js, meta_to_js, walk_document_js};
use crate::engine::{
    ConvertOpts, LintOutput, ParseOpts, build_context, chunk_direct, chunk_doc, convert_direct,
    diff_direct, lint_direct, lint_doc, parse_compat, parse_document, parse_math, render_document,
    render_pdf, sniff,
};

const DOC_BUSY_MSG: &str = "Document is busy (active operation or walk in progress)";
const ASYNC_PROGRESS_MAX_QUEUE_SIZE: usize = 256;

fn doc_busy_error() -> Error {
    Error::new(Status::GenericFailure, DOC_BUSY_MSG)
}

/// RAII checkout guard that briefly locks `Document`'s slot, takes ownership of the
/// `Pandoc` AST, releases the mutex immediately, and restores the AST on drop (even on
/// JS throw or Rust error). Ensures the mutex is NEVER held across JS callbacks.
struct DocCheckout {
    slot: Arc<Mutex<Option<Pandoc>>>,
    doc: Pandoc,
}

impl DocCheckout {
    fn acquire(slot: &Arc<Mutex<Option<Pandoc>>>) -> Result<Self> {
        let mut guard = slot
            .lock()
            .map_err(|_| Error::new(Status::GenericFailure, "document lock was poisoned"))?;
        let doc = guard.take().ok_or_else(doc_busy_error)?;
        drop(guard);
        Ok(Self {
            slot: Arc::clone(slot),
            doc,
        })
    }

    fn doc(&self) -> &Pandoc {
        &self.doc
    }

    fn replace(&mut self, updated: Pandoc) {
        let old = std::mem::replace(&mut self.doc, updated);
        drop_deep(old);
    }
}

impl Drop for DocCheckout {
    fn drop(&mut self) {
        let doc = std::mem::take(&mut self.doc);
        if Arc::strong_count(&self.slot) == 1 {
            drop_deep(doc);
            return;
        }
        match self.slot.lock() {
            Ok(mut guard) => {
                *guard = Some(doc);
            }
            Err(mut poisoned) => {
                **poisoned.get_mut() = Some(doc);
            }
        }
    }
}

/// Input accepted by Weavon Node APIs: UTF-8 string, Buffer, or Uint8Array.
pub type JsInput<'env> = Either3<String, BufferSlice<'env>, Uint8ArraySlice<'env>>;

fn input_to_bytes(input: JsInput<'_>) -> Vec<u8> {
    match input {
        Either3::A(s) => s.into_bytes(),
        Either3::B(buf) => buf.as_ref().to_vec(),
        Either3::C(u8arr) => u8arr.as_ref().to_vec(),
    }
}

/// Progress event delivered to JS progress callbacks.
#[napi(object)]
pub struct ProgressEventObj {
    pub stage: String,
    pub file_index: Option<u32>,
    pub file_total: Option<u32>,
    pub message: Option<String>,
}

impl From<&ProgressEvent> for ProgressEventObj {
    fn from(ev: &ProgressEvent) -> Self {
        Self {
            stage: ev.stage.as_str().to_owned(),
            file_index: ev.file_index.map(|v| v as u32),
            file_total: ev.file_total.map(|v| v as u32),
            message: ev.message.clone(),
        }
    }
}

type ProgressErrorSlot = Arc<Mutex<Option<String>>>;

/// Shared state tracking in-flight async progress deliveries and any callback error.
struct AsyncProgressTracker {
    pending: Mutex<usize>,
    cv: Condvar,
    error: ProgressErrorSlot,
    cancel: weavon_core::CancelToken,
}

impl AsyncProgressTracker {
    fn new(cancel: weavon_core::CancelToken) -> Arc<Self> {
        Arc::new(Self {
            pending: Mutex::new(0),
            cv: Condvar::new(),
            error: Arc::new(Mutex::new(None)),
            cancel,
        })
    }

    fn has_error(&self) -> bool {
        self.error
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false)
    }

    fn record_error(&self, message: String) {
        if let Ok(mut guard) = self.error.lock()
            && guard.is_none()
        {
            *guard = Some(message);
        }
        self.cancel.cancel();
    }

    fn take_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|mut guard| guard.take())
    }

    fn begin_delivery(self: &Arc<Self>) -> PendingDeliveryGuard {
        let mut count = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        *count += 1;
        drop(count);
        PendingDeliveryGuard {
            tracker: Arc::clone(self),
        }
    }
}

struct PendingDeliveryGuard {
    tracker: Arc<AsyncProgressTracker>,
}

impl Drop for PendingDeliveryGuard {
    fn drop(&mut self) {
        let mut count = self
            .tracker
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *count = count.saturating_sub(1);
        if *count == 0 {
            self.tracker.cv.notify_all();
        }
    }
}

type AsyncProgressTsfn = ThreadsafeFunction<
    ProgressEventObj,
    UnknownReturnValue,
    ProgressEventObj,
    Status,
    false,
    false,
    ASYNC_PROGRESS_MAX_QUEUE_SIZE,
>;

/// Progress sink backed by a bounded `ThreadsafeFunction` for off-main-thread `AsyncTask`s.
/// Captures any JS exception thrown by the progress callback (or queue/dispatch failure),
/// cancels the in-flight conversion, and lets `ConvertTask` reject the returned Promise.
struct TsfnProgressSink {
    tsfn: AsyncProgressTsfn,
    tracker: Arc<AsyncProgressTracker>,
}

impl TsfnProgressSink {
    fn wait_for_drain(&self) {
        let mut count = self
            .tracker
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        while *count > 0 && !self.tsfn.aborted() {
            let (next, _) = self
                .tracker
                .cv
                .wait_timeout(count, Duration::from_millis(50))
                .unwrap_or_else(|e| e.into_inner());
            count = next;
        }
    }

    fn take_error(&self) -> Option<String> {
        self.tracker.take_error()
    }
}

impl ProgressSink for TsfnProgressSink {
    fn on_progress(&self, event: &ProgressEvent) {
        if self.tracker.has_error() {
            return;
        }
        let delivery_guard = self.tracker.begin_delivery();
        let tracker_cb = Arc::clone(&self.tracker);
        let status = self.tsfn.call_with_return_value(
            ProgressEventObj::from(event),
            ThreadsafeFunctionCallMode::NonBlocking,
            move |res, _env| {
                let _guard = delivery_guard;
                if let Err(err) = res {
                    let msg = if err.reason.is_empty() {
                        "progress callback threw an error".to_owned()
                    } else {
                        err.reason
                    };
                    tracker_cb.record_error(msg);
                }
                Ok(())
            },
        );
        if status != Status::Ok {
            let msg = if status == Status::QueueFull {
                format!("progress callback queue full (limit: {ASYNC_PROGRESS_MAX_QUEUE_SIZE})")
            } else {
                format!("progress callback dispatch failed ({status:?})")
            };
            self.tracker.record_error(msg);
        }
    }
}

type SyncProgressPair = (Option<Arc<dyn ProgressSink>>, Option<ProgressErrorSlot>);

/// Synchronous progress sink used on the JS main thread during sync operations.
struct SyncProgressSink {
    js_thread: std::thread::ThreadId,
    env: napi::sys::napi_env,
    cb_raw: napi::sys::napi_value,
    error: ProgressErrorSlot,
    cancel: weavon_core::CancelToken,
}

impl SyncProgressSink {
    fn has_error(&self) -> bool {
        self.error
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(true)
    }

    fn record_error(&self, message: String) {
        if let Ok(mut guard) = self.error.lock()
            && guard.is_none()
        {
            *guard = Some(message);
        }
        self.cancel.cancel();
    }
}

// SAFETY: `SyncProgressSink` only touches `env` / `cb_raw` after verifying
// `std::thread::current().id() == self.js_thread`, and only lives for the
// duration of one synchronous call on the JS thread.
unsafe impl Send for SyncProgressSink {}
unsafe impl Sync for SyncProgressSink {}

impl ProgressSink for SyncProgressSink {
    fn on_progress(&self, event: &ProgressEvent) {
        if std::thread::current().id() != self.js_thread || self.has_error() {
            return;
        }
        let mut pending = false;
        // SAFETY: verified we are on the JS thread during the active N-API handle scope.
        let pending_status =
            unsafe { napi::sys::napi_is_exception_pending(self.env, &raw mut pending) };
        if pending_status != napi::sys::Status::napi_ok || pending {
            self.record_error("pending JS exception before progress callback".to_owned());
            return;
        }
        // SAFETY: verified we are on the JS thread during the active N-API handle scope
        // with no active pending JS exception.
        let res = unsafe {
            use napi::bindgen_prelude::FromNapiValue;
            Function::<ProgressEventObj, UnknownReturnValue>::from_napi_value(self.env, self.cb_raw)
        }
        .and_then(|func| func.call(ProgressEventObj::from(event)));
        if let Err(err) = res {
            let mut still_pending = false;
            // SAFETY: still on the JS thread; clear any pending JS exception so no
            // subsequent N-API call runs while an exception is pending.
            if unsafe { napi::sys::napi_is_exception_pending(self.env, &raw mut still_pending) }
                == napi::sys::Status::napi_ok
                && still_pending
            {
                let mut ignored = std::ptr::null_mut();
                let _ = unsafe {
                    napi::sys::napi_get_and_clear_last_exception(self.env, &raw mut ignored)
                };
            }
            let msg = if err.reason.is_empty() {
                "progress callback threw an error".to_owned()
            } else {
                err.reason
            };
            self.record_error(msg);
        }
    }
}

fn extract_sync_progress(
    env: &Env,
    options: Option<&Object<'_>>,
    cancel_token: &mut Option<weavon_core::CancelToken>,
) -> Result<SyncProgressPair> {
    let Some(opts) = options else {
        return Ok((None, None));
    };
    let val: Option<Unknown<'_>> = opts.get("progress")?;
    let Some(val) = val else {
        return Ok((None, None));
    };
    if matches!(val.get_type()?, ValueType::Undefined | ValueType::Null) {
        return Ok((None, None));
    }
    if val.get_type()? != ValueType::Function {
        return Err(Error::new(
            Status::InvalidArg,
            "progress must be a function.",
        ));
    }
    let token = cancel_token
        .get_or_insert_with(weavon_core::CancelToken::new)
        .clone();
    let error = Arc::new(Mutex::new(None));
    let sink = Arc::new(SyncProgressSink {
        js_thread: std::thread::current().id(),
        env: env.raw(),
        cb_raw: val.value().value,
        error: Arc::clone(&error),
        cancel: token,
    });
    Ok((Some(sink), Some(error)))
}

fn check_sync_progress_error(err_slot: Option<Arc<Mutex<Option<String>>>>) -> Result<()> {
    if let Some(arc) = err_slot
        && let Ok(mut guard) = arc.lock()
        && let Some(msg) = guard.take()
    {
        return Err(Error::new(
            Status::GenericFailure,
            format!("progress callback failed: {msg}"),
        ));
    }
    Ok(())
}

fn extract_cancel_token(options: Option<&Object<'_>>) -> Result<Option<weavon_core::CancelToken>> {
    let Some(opts) = options else {
        return Ok(None);
    };
    let val: Option<Unknown<'_>> = opts.get("cancelToken")?;
    let Some(val) = val else {
        return Ok(None);
    };
    if matches!(val.get_type()?, ValueType::Undefined | ValueType::Null) {
        return Ok(None);
    }
    let token: Option<ClassInstance<CancelToken>> = opts.get("cancelToken")?;
    Ok(token.map(|t| t.inner.clone()))
}

fn extract_opt_string(options: Option<&Object<'_>>, key: &str) -> Result<Option<String>> {
    let Some(opts) = options else {
        return Ok(None);
    };
    let val: Option<Unknown<'_>> = opts.get(key)?;
    let Some(val) = val else {
        return Ok(None);
    };
    if matches!(val.get_type()?, ValueType::Undefined | ValueType::Null) {
        return Ok(None);
    }
    opts.get::<String>(key)
}

fn extract_opt_bool(options: Option<&Object<'_>>, key: &str) -> Result<bool> {
    let Some(opts) = options else {
        return Ok(false);
    };
    let val: Option<Unknown<'_>> = opts.get(key)?;
    let Some(val) = val else {
        return Ok(false);
    };
    if matches!(val.get_type()?, ValueType::Undefined | ValueType::Null) {
        return Ok(false);
    }
    Ok(opts.get::<bool>(key)?.unwrap_or(false))
}

fn extract_opt_i64(options: Option<&Object<'_>>, key: &str) -> Result<Option<i64>> {
    let Some(opts) = options else {
        return Ok(None);
    };
    let val: Option<Unknown<'_>> = opts.get(key)?;
    let Some(val) = val else {
        return Ok(None);
    };
    if matches!(val.get_type()?, ValueType::Undefined | ValueType::Null) {
        return Ok(None);
    }
    opts.get::<i64>(key)
}

fn extract_opt_usize(options: Option<&Object<'_>>, key: &str) -> Result<Option<usize>> {
    let Some(v) = extract_opt_i64(options, key)? else {
        return Ok(None);
    };
    if v < 0 {
        return Err(Error::new(
            Status::InvalidArg,
            format!("{key} must be a non-negative integer."),
        ));
    }
    Ok(Some(v as usize))
}

fn extract_standards(options: Option<&Object<'_>>) -> Result<Option<Vec<String>>> {
    let Some(opts) = options else {
        return Ok(None);
    };
    let val: Option<Unknown<'_>> = opts.get("standard")?;
    let Some(val) = val else {
        return Ok(None);
    };
    if matches!(val.get_type()?, ValueType::Undefined | ValueType::Null) {
        return Ok(None);
    }
    if val.get_type()? == ValueType::String {
        let s: String = opts.get("standard")?.unwrap_or_default();
        return Ok(Some(vec![s]));
    }
    if val.is_array()? {
        let arr: Array<'_> = opts.get("standard")?.ok_or_else(|| {
            Error::new(
                Status::InvalidArg,
                "standard must be a string or string array.",
            )
        })?;
        let mut out = Vec::with_capacity(arr.len() as usize);
        for i in 0..arr.len() {
            let item: String = arr.get(i)?.ok_or_else(|| {
                Error::new(Status::InvalidArg, "standard entries must be strings.")
            })?;
            out.push(item);
        }
        return Ok(Some(out));
    }
    Err(Error::new(
        Status::InvalidArg,
        "standard must be a string or string array.",
    ))
}

fn extract_media(options: Option<&Object<'_>>) -> Result<Option<BTreeMap<String, Vec<u8>>>> {
    let Some(opts) = options else {
        return Ok(None);
    };
    let val: Option<Unknown<'_>> = opts.get("media")?;
    let Some(val) = val else {
        return Ok(None);
    };
    if matches!(val.get_type()?, ValueType::Undefined | ValueType::Null) {
        return Ok(None);
    }
    if val.get_type()? != ValueType::Object || val.is_array()? {
        return Err(Error::new(
            Status::InvalidArg,
            "the media option must be an object that maps paths to files.",
        ));
    }
    let media_obj: Object<'_> = opts
        .get("media")?
        .ok_or_else(|| Error::new(Status::InvalidArg, "media must be an object."))?;
    let mut map = BTreeMap::new();
    for path in Object::keys(&media_obj)? {
        let entry: JsInput<'_> = media_obj.get(&path)?.ok_or_else(|| {
            Error::new(Status::InvalidArg, format!("invalid media entry '{path}'"))
        })?;
        map.insert(path, input_to_bytes(entry));
    }
    Ok(Some(map))
}

fn output_to_either(output: Output) -> Either<String, Buffer> {
    match output {
        Output::Text(text) => Either::A(text.into_string()),
        Output::Binary(bytes) => Either::B(Buffer::from(bytes)),
    }
}

fn lint_output_to_js<'env>(env: &'env Env, out: LintOutput) -> Result<Unknown<'env>> {
    match out {
        LintOutput::Diagnostics(findings, sources) => {
            Ok(diagnostics_to_js(env, &findings, &sources)?.to_unknown())
        }
        LintOutput::SarifJson(text) => {
            let val: serde_json::Value = serde_json::from_str(&text)
                .map_err(|e| Error::new(Status::GenericFailure, e.to_string()))?;
            env.to_js_value(&val)
        }
        LintOutput::Human(text) => Ok(env.create_string(&text)?.to_unknown()),
    }
}

/// Cooperative cancellation token for Weavon conversions.
#[napi]
#[derive(Clone)]
pub struct CancelToken {
    inner: weavon_core::CancelToken,
}

#[napi]
impl CancelToken {
    /// Creates a new uncancelled token.
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: weavon_core::CancelToken::new(),
        }
    }

    /// Signals cancellation. All operations sharing this token stop at their next checkpoint.
    #[napi]
    pub fn cancel(&self) {
        self.inner.cancel();
    }

    /// Returns `true` after `cancel()` has been called.
    #[napi(getter)]
    pub fn is_cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

/// In-memory Weavon document holding the Rust `Pandoc` AST directly (`Arc<Mutex<Option<Pandoc>>>`).
#[napi]
pub struct Document {
    inner: Arc<Mutex<Option<Pandoc>>>,
}

impl Drop for Document {
    fn drop(&mut self) {
        if let Some(mutex) = Arc::get_mut(&mut self.inner)
            && let Ok(slot) = mutex.get_mut()
            && let Some(doc) = slot.take()
        {
            drop_deep(doc);
        }
    }
}

#[napi]
impl Document {
    /// Parses a string, Buffer, or Uint8Array directly into an in-memory Rust `Pandoc` AST.
    #[napi(factory)]
    pub fn parse(env: Env, input: JsInput<'_>, options: Option<Object<'_>>) -> Result<Self> {
        let bytes = input_to_bytes(input);
        let from = extract_opt_string(options.as_ref(), "from")?;
        let compat_str = extract_opt_string(options.as_ref(), "compat")?;
        let mode = parse_compat(compat_str.as_deref())?;
        let standalone = extract_opt_bool(options.as_ref(), "standalone")?;
        let main_content = extract_opt_bool(options.as_ref(), "mainContent")?;
        let clean = extract_opt_bool(options.as_ref(), "clean")?;
        let base_url = extract_opt_string(options.as_ref(), "baseUrl")?;
        let source_date_epoch = extract_opt_i64(options.as_ref(), "sourceDateEpoch")?;
        let media = extract_media(options.as_ref())?;
        let mut cancel_token = extract_cancel_token(options.as_ref())?;
        let (progress, prog_err) =
            extract_sync_progress(&env, options.as_ref(), &mut cancel_token)?;

        let mut ctx = build_context(
            mode,
            cancel_token,
            progress,
            source_date_epoch,
            media.as_ref(),
        )?;
        let opts = ParseOpts {
            from,
            compat: mode,
            standalone,
            main_content,
            clean,
            base_url,
        };
        let res = parse_document(&bytes, &opts, &mut ctx);
        check_sync_progress_error(prog_err)?;
        let doc = res?;
        Ok(Document {
            inner: Arc::new(Mutex::new(Some(doc))),
        })
    }

    /// Renders this document directly from Rust memory into `to` format (`string` or `Buffer`).
    #[napi]
    pub fn to_format(
        &self,
        env: Env,
        to: String,
        options: Option<Object<'_>>,
    ) -> Result<Either<String, Buffer>> {
        let compat_str = extract_opt_string(options.as_ref(), "compat")?;
        let mode = parse_compat(compat_str.as_deref())?;
        let standalone = extract_opt_bool(options.as_ref(), "standalone")?;
        let math_str = extract_opt_string(options.as_ref(), "math")?;
        let math = parse_math(math_str.as_deref(), mode)?;
        let source_date_epoch = extract_opt_i64(options.as_ref(), "sourceDateEpoch")?;
        let media = extract_media(options.as_ref())?;
        let mut cancel_token = extract_cancel_token(options.as_ref())?;
        let (progress, prog_err) =
            extract_sync_progress(&env, options.as_ref(), &mut cancel_token)?;

        let mut ctx = build_context(
            mode,
            cancel_token,
            progress,
            source_date_epoch,
            media.as_ref(),
        )?;
        let checkout = DocCheckout::acquire(&self.inner)?;
        let res = render_document(checkout.doc(), &to, mode, standalone, math, &mut ctx);
        drop(checkout);
        check_sync_progress_error(prog_err)?;
        Ok(output_to_either(res?))
    }

    /// Renders this document directly to PDF bytes using the embedded PDF engine.
    #[napi]
    pub fn to_pdf(&self, env: Env, options: Option<Object<'_>>) -> Result<Buffer> {
        let preset = extract_opt_string(options.as_ref(), "preset")?;
        let standards = extract_standards(options.as_ref())?;
        let css = extract_opt_string(options.as_ref(), "css")?;
        let source_date_epoch = extract_opt_i64(options.as_ref(), "sourceDateEpoch")?;
        let media = extract_media(options.as_ref())?;
        let mut cancel_token = extract_cancel_token(options.as_ref())?;
        let (progress, prog_err) =
            extract_sync_progress(&env, options.as_ref(), &mut cancel_token)?;

        let mut ctx = build_context(
            CompatMode::Native,
            cancel_token,
            progress,
            source_date_epoch,
            media.as_ref(),
        )?;
        let checkout = DocCheckout::acquire(&self.inner)?;
        let res = render_pdf(
            checkout.doc(),
            preset.as_deref(),
            standards.as_deref(),
            css,
            &mut ctx,
        );
        drop(checkout);
        check_sync_progress_error(prog_err)?;
        Ok(Buffer::from(res?))
    }

    /// Serializes this document to Pandoc JSON.
    #[napi]
    pub fn to_json(&self) -> Result<String> {
        let checkout = DocCheckout::acquire(&self.inner)?;
        let out = json::to_json(checkout.doc());
        drop(checkout);
        Ok(out)
    }

    /// Returns the number of top-level blocks in this document.
    #[napi]
    pub fn block_count(&self) -> Result<u32> {
        let guard = self
            .inner
            .lock()
            .map_err(|_| Error::new(Status::GenericFailure, "document lock was poisoned"))?;
        let doc = guard.as_ref().ok_or_else(doc_busy_error)?;
        Ok(doc.blocks.len() as u32)
    }

    /// Returns the document metadata as a plain JS object.
    #[napi]
    pub fn meta<'env>(&self, env: &'env Env) -> Result<Object<'env>> {
        let checkout = DocCheckout::acquire(&self.inner)?;
        let result = meta_to_js(env, &checkout.doc().meta);
        drop(checkout);
        result
    }

    /// Walks the Rust `Pandoc` AST in-process, ONLY converting AST nodes whose type name
    /// appears in `callbacks`, and applies returned edits atomically.
    ///
    /// No lock is held while callbacks execute; re-entrant calls on the same document fail
    /// immediately with a busy error. If any callback throws or returns invalid data, the
    /// document remains completely unchanged.
    #[napi]
    pub fn walk<'env>(
        &self,
        env: &'env Env,
        this: This<'env>,
        callbacks: Object<'env>,
    ) -> Result<This<'env>> {
        let mut checkout = DocCheckout::acquire(&self.inner)?;
        if let Some(updated) = walk_document_js(env, checkout.doc(), &callbacks)? {
            checkout.replace(updated);
        }
        drop(checkout);
        Ok(this)
    }

    /// Splits this document into RAG chunks directly from the in-memory AST.
    #[napi]
    pub fn chunks<'env>(&self, env: &'env Env, options: Option<Object<'_>>) -> Result<Array<'env>> {
        let max_tokens = extract_opt_usize(options.as_ref(), "maxTokens")?.unwrap_or(512);
        let overlap = extract_opt_usize(options.as_ref(), "overlapTokens")?
            .or(extract_opt_usize(options.as_ref(), "overlap")?)
            .unwrap_or(0);
        let clean = extract_opt_bool(options.as_ref(), "clean")?;
        let mut cancel_token = extract_cancel_token(options.as_ref())?;
        let (progress, prog_err) = extract_sync_progress(env, options.as_ref(), &mut cancel_token)?;

        let mut ctx = build_context(CompatMode::Native, cancel_token, progress, None, None)?;
        let checkout = DocCheckout::acquire(&self.inner)?;
        let res = chunk_doc(checkout.doc(), max_tokens, overlap, clean, &mut ctx);
        drop(checkout);
        check_sync_progress_error(prog_err)?;
        chunks_to_js(env, &res?)
    }

    /// Lints this document directly from the in-memory AST.
    #[napi]
    pub fn lint<'env>(&self, env: &'env Env, options: Option<Object<'_>>) -> Result<Unknown<'env>> {
        let format =
            extract_opt_string(options.as_ref(), "format")?.unwrap_or_else(|| "json".to_owned());
        let mut cancel_token = extract_cancel_token(options.as_ref())?;
        let (progress, prog_err) = extract_sync_progress(env, options.as_ref(), &mut cancel_token)?;

        let mut ctx = build_context(CompatMode::Native, cancel_token, progress, None, None)?;
        let checkout = DocCheckout::acquire(&self.inner)?;
        let res = lint_doc(checkout.doc(), None, &format, &mut ctx);
        drop(checkout);
        check_sync_progress_error(prog_err)?;
        lint_output_to_js(env, res?)
    }
}

/// Version metadata object matching the WASM binding schema.
#[napi(object)]
pub struct VersionInfo {
    pub version: String,
    #[napi(js_name = "pandoc_version")]
    pub pandoc_version: String,
    pub features: Vec<String>,
}

/// Returns Weavon version, Pandoc compatibility version, and compiled features.
#[napi]
pub fn version() -> VersionInfo {
    VersionInfo {
        version: weavon::WEAVON_VERSION.to_owned(),
        pandoc_version: weavon::PANDOC_VERSION.to_owned(),
        features: vec![
            "markdown".to_owned(),
            "html".to_owned(),
            "pdf".to_owned(),
            "latex".to_owned(),
            "office".to_owned(),
            "epub".to_owned(),
            "academic".to_owned(),
            "all-formats".to_owned(),
        ],
    }
}

/// Returns the detected format of `input`, or `null` if no format signature matched.
#[napi]
pub fn sniff_format(input: JsInput<'_>) -> Result<Option<String>> {
    let bytes = input_to_bytes(input);
    Ok(sniff(&bytes)?.map(str::to_owned))
}

struct ParsedConvertOptions {
    opts: ConvertOpts,
    source_date_epoch: Option<i64>,
    media: Option<BTreeMap<String, Vec<u8>>>,
    cancel_token: Option<weavon_core::CancelToken>,
}

fn parse_convert_options(options: Option<&Object<'_>>) -> Result<ParsedConvertOptions> {
    let to = extract_opt_string(options, "to")?.unwrap_or_else(|| "html".to_owned());
    let from = extract_opt_string(options, "from")?;
    let compat_str = extract_opt_string(options, "compat")?;
    let mode = parse_compat(compat_str.as_deref())?;
    let standalone = extract_opt_bool(options, "standalone")?;
    let math_str = extract_opt_string(options, "math")?;
    let math = parse_math(math_str.as_deref(), mode)?;
    let pdf_engine =
        extract_opt_string(options, "pdfEngine")?.or(extract_opt_string(options, "pdf_engine")?);
    let main_content =
        extract_opt_bool(options, "mainContent")? || extract_opt_bool(options, "main_content")?;
    let clean = extract_opt_bool(options, "clean")?;
    let base_url =
        extract_opt_string(options, "baseUrl")?.or(extract_opt_string(options, "base_url")?);
    let source_date_epoch = extract_opt_i64(options, "sourceDateEpoch")?
        .or(extract_opt_i64(options, "source_date_epoch")?);
    let media = extract_media(options)?;
    let cancel_token = extract_cancel_token(options)?;
    let opts = ConvertOpts {
        from,
        to,
        compat: mode,
        standalone,
        math,
        pdf_engine,
        main_content,
        clean,
        base_url,
    };
    Ok(ParsedConvertOptions {
        opts,
        source_date_epoch,
        media,
        cancel_token,
    })
}

/// Synchronously converts a document (`string` for text formats, `Buffer` for binary formats).
#[napi]
pub fn convert(
    env: Env,
    input: JsInput<'_>,
    options: Option<Object<'_>>,
) -> Result<Either<String, Buffer>> {
    let bytes = input_to_bytes(input);
    let mut parsed = parse_convert_options(options.as_ref())?;
    let (progress, prog_err) =
        extract_sync_progress(&env, options.as_ref(), &mut parsed.cancel_token)?;
    let mut ctx = build_context(
        parsed.opts.compat,
        parsed.cancel_token,
        progress,
        parsed.source_date_epoch,
        parsed.media.as_ref(),
    )?;
    let res = convert_direct(&bytes, &parsed.opts, &mut ctx);
    check_sync_progress_error(prog_err)?;
    Ok(output_to_either(res?))
}

/// Synchronously converts a document and always returns a `Buffer`.
#[napi]
pub fn convert_bytes(env: Env, input: JsInput<'_>, options: Option<Object<'_>>) -> Result<Buffer> {
    let bytes = input_to_bytes(input);
    let mut parsed = parse_convert_options(options.as_ref())?;
    let (progress, prog_err) =
        extract_sync_progress(&env, options.as_ref(), &mut parsed.cancel_token)?;
    let mut ctx = build_context(
        parsed.opts.compat,
        parsed.cancel_token,
        progress,
        parsed.source_date_epoch,
        parsed.media.as_ref(),
    )?;
    let res = convert_direct(&bytes, &parsed.opts, &mut ctx);
    check_sync_progress_error(prog_err)?;
    Ok(Buffer::from(res?.into_bytes()))
}

/// Background libuv worker task for `convertAsync`.
pub struct ConvertTask {
    input: Vec<u8>,
    opts: ConvertOpts,
    source_date_epoch: Option<i64>,
    media: Option<BTreeMap<String, Vec<u8>>>,
    cancel_token: Option<weavon_core::CancelToken>,
    progress_sink: Option<Arc<TsfnProgressSink>>,
}

#[napi]
impl Task for ConvertTask {
    type Output = Output;
    type JsValue = Either<String, Buffer>;

    fn compute(&mut self) -> Result<Self::Output> {
        let progress = self
            .progress_sink
            .as_ref()
            .map(|sink| Arc::clone(sink) as Arc<dyn ProgressSink>);
        let mut ctx = build_context(
            self.opts.compat,
            self.cancel_token.clone(),
            progress,
            self.source_date_epoch,
            self.media.as_ref(),
        )?;
        let res = convert_direct(&self.input, &self.opts, &mut ctx).map_err(Error::from);
        drop(ctx);
        if let Some(ref sink) = self.progress_sink {
            sink.wait_for_drain();
            if let Some(msg) = sink.take_error() {
                return Err(Error::new(
                    Status::GenericFailure,
                    format!("progress callback failed: {msg}"),
                ));
            }
        }
        res
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        self.progress_sink = None;
        Ok(output_to_either(output))
    }

    fn reject(&mut self, _env: Env, err: Error) -> Result<Self::JsValue> {
        self.progress_sink = None;
        Err(err)
    }
}

/// Asynchronously converts a document on the libuv thread pool off the JS event loop,
/// allowing `CancelToken.cancel()` to stop in-flight conversions.
#[napi]
pub fn convert_async(
    input: JsInput<'_>,
    options: Option<Object<'_>>,
) -> Result<AsyncTask<ConvertTask>> {
    let bytes = input_to_bytes(input);
    let parsed = parse_convert_options(options.as_ref())?;
    let mut cancel_token = parsed.cancel_token;
    let progress_sink: Option<Arc<TsfnProgressSink>> = if let Some(ref o) = options {
        let val: Option<Unknown<'_>> = o.get("progress")?;
        if let Some(v) = val
            && !matches!(v.get_type()?, ValueType::Undefined | ValueType::Null)
        {
            if v.get_type()? != ValueType::Function {
                return Err(Error::new(
                    Status::InvalidArg,
                    "progress must be a function.",
                ));
            }
            let cb: Function<'_, ProgressEventObj, UnknownReturnValue> = o
                .get("progress")?
                .ok_or_else(|| Error::new(Status::InvalidArg, "progress must be a function."))?;
            let tsfn = cb
                .build_threadsafe_function::<ProgressEventObj>()
                .callee_handled::<false>()
                .max_queue_size::<ASYNC_PROGRESS_MAX_QUEUE_SIZE>()
                .build()?;
            let token = cancel_token
                .get_or_insert_with(weavon_core::CancelToken::new)
                .clone();
            let tracker = AsyncProgressTracker::new(token);
            Some(Arc::new(TsfnProgressSink { tsfn, tracker }))
        } else {
            None
        }
    } else {
        None
    };

    Ok(AsyncTask::new(ConvertTask {
        input: bytes,
        opts: parsed.opts,
        source_date_epoch: parsed.source_date_epoch,
        media: parsed.media,
        cancel_token,
        progress_sink,
    }))
}

/// Compares two documents block-by-block and word-by-word.
#[napi]
pub fn diff(
    env: Env,
    old_input: JsInput<'_>,
    new_input: JsInput<'_>,
    options: Option<Object<'_>>,
) -> Result<Either<String, Buffer>> {
    let old_bytes = input_to_bytes(old_input);
    let new_bytes = input_to_bytes(new_input);
    let from = extract_opt_string(options.as_ref(), "from")?;
    let old_from = extract_opt_string(options.as_ref(), "oldFormat")?.or_else(|| from.clone());
    let new_from = extract_opt_string(options.as_ref(), "newFormat")?.or(from);
    let to =
        extract_opt_string(options.as_ref(), "to")?.unwrap_or_else(|| "criticmarkup".to_owned());
    let author = extract_opt_string(options.as_ref(), "author")?;
    let date = extract_opt_string(options.as_ref(), "date")?;
    let source_date_epoch = extract_opt_i64(options.as_ref(), "sourceDateEpoch")?
        .or(extract_opt_i64(options.as_ref(), "source_date_epoch")?);
    let mut cancel_token = extract_cancel_token(options.as_ref())?;
    let (progress, prog_err) = extract_sync_progress(&env, options.as_ref(), &mut cancel_token)?;

    let mut ctx = build_context(
        CompatMode::Native,
        cancel_token,
        progress,
        source_date_epoch,
        None,
    )?;
    let res = diff_direct(
        &old_bytes,
        old_from.as_deref(),
        &new_bytes,
        new_from.as_deref(),
        &to,
        author.as_deref(),
        date.as_deref(),
        &mut ctx,
    );
    check_sync_progress_error(prog_err)?;
    Ok(output_to_either(res?))
}

/// Splits a document into RAG chunks.
#[napi]
pub fn chunk<'env>(
    env: &'env Env,
    input: JsInput<'_>,
    options: Option<Object<'_>>,
) -> Result<Array<'env>> {
    let bytes = input_to_bytes(input);
    let from = extract_opt_string(options.as_ref(), "from")?;
    let max_tokens = extract_opt_usize(options.as_ref(), "maxTokens")?
        .or(extract_opt_usize(options.as_ref(), "max_tokens")?)
        .unwrap_or(512);
    let overlap = extract_opt_usize(options.as_ref(), "overlapTokens")?
        .or(extract_opt_usize(options.as_ref(), "overlap_tokens")?)
        .or(extract_opt_usize(options.as_ref(), "overlap")?)
        .unwrap_or(64);
    let main_content = extract_opt_bool(options.as_ref(), "mainContent")?
        || extract_opt_bool(options.as_ref(), "main_content")?;
    let clean = extract_opt_bool(options.as_ref(), "clean")?;
    let mut cancel_token = extract_cancel_token(options.as_ref())?;
    let (progress, prog_err) = extract_sync_progress(env, options.as_ref(), &mut cancel_token)?;

    let mut ctx = build_context(CompatMode::Native, cancel_token, progress, None, None)?;
    let res = chunk_direct(
        &bytes,
        from.as_deref(),
        max_tokens,
        overlap,
        main_content,
        clean,
        &mut ctx,
    );
    check_sync_progress_error(prog_err)?;
    chunks_to_js(env, &res?)
}

/// Checks a document and returns lint diagnostics (`json` array, `sarif` object, or `human` string).
#[napi]
pub fn lint<'env>(
    env: &'env Env,
    input: JsInput<'_>,
    options: Option<Object<'_>>,
) -> Result<Unknown<'env>> {
    let bytes = input_to_bytes(input);
    let from = extract_opt_string(options.as_ref(), "from")?;
    let format =
        extract_opt_string(options.as_ref(), "format")?.unwrap_or_else(|| "json".to_owned());
    let mut cancel_token = extract_cancel_token(options.as_ref())?;
    let (progress, prog_err) = extract_sync_progress(env, options.as_ref(), &mut cancel_token)?;

    let mut ctx = build_context(CompatMode::Native, cancel_token, progress, None, None)?;
    let res = lint_direct(&bytes, from.as_deref(), &format, &mut ctx);
    check_sync_progress_error(prog_err)?;
    lint_output_to_js(env, res?)
}
