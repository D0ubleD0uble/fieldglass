//! The extension's long calls as napi `AsyncTask`s (#1527), so a multi-second
//! render runs on a libuv pool thread rather than the extension host's.
//!
//! One internal entry point, `Handle.runOffThread(method, args, signal)`, for
//! the nine methods the extension's `OFF_THREAD_METHODS` lists. The arguments
//! are read on the host's thread exactly as the synchronous method reads them,
//! the call runs on the pool thread through the same Rust twin, and a refusal
//! is thrown in `resolve` through [`RenderError::throw`], so it rejects with
//! the shape the synchronous call throws: `code`, `rangeRefusal`, `help`,
//! `cause`.
//!
//! An abort of `signal` sets a [`CancelFlag`] the work runs under, so it stops
//! at its next row or chunk and fails as `canceled`. napi itself only cancels
//! work that has not started; the extension rejects at once on abort, and the
//! work, if it had started, ends soon after without being read.
//!
//! The public `*Async` methods (#1085) run on the same task: `decodeAsync`,
//! `renderGridAsync` and the rest take the synchronous method's arguments and
//! then `asyncOptions`, `{ signal }`, and resolve to what it returns. Their
//! `signal` follows the WHATWG rules for a promise-returning API: a signal
//! already aborted rejects at once with `signal.reason` and starts nothing,
//! and an abort while the call waits or runs rejects with `signal.reason`
//! too. The promise settles only once the work on the pool thread has
//! stopped, at its next row or chunk, so a caller that awaits it knows the
//! thread and the handle are free again. A refusal of the arguments, or of a
//! closed handle, rejects rather than throws.
//!
//! `runOffThread` stays as it was, for its nine methods: the internal entry
//! point the extension used before the `*Async` methods existed.

use std::panic::{AssertUnwindSafe, catch_unwind};

use fieldglass::Error;
use fieldglass::cancel::{self, CancelFlag};
use napi::bindgen_prelude::{
    AbortSignal, AsyncTask, ClassInstance, Either, Either8, FnArgs, FromNapiValue, Function,
    FunctionRef, JsObjectValue, Object, ObjectRef, PromiseRaw, ToNapiValue, Uint8Array, Unknown,
};
use napi::{Env, JsValue, Task, ValueType};
use napi_derive::napi;

use crate::handle::{
    object_arg, object_arg_or_absent, strict_object_arg, target_arg, target_with_file,
};
use crate::{
    ContourSpacing, DecodedGrid, DisplayGrid, Handle, LineResult, ProbeResult, ProjectedOverlay,
    ProjectedVectors, RenderError, RenderOptions, RenderedGrid, VectorPair,
};

/// The methods `runOffThread` runs: the extension's nine long calls, as they
/// were before the `*Async` methods (#1527).
const RUN_OFF_THREAD: [&str; 9] = [
    "renderGrid",
    "projectOverlay",
    "projectContours",
    "projectVectors",
    "probePixel",
    "zonalMean",
    "decodeLine",
    "decodeLineCombined",
    "exportCsv",
];

/// One of the long calls, with its arguments read on the host's thread.
#[derive(Debug)]
enum OffThreadCall {
    RenderGrid {
        target: serde_json::Value,
        options: RenderOptions,
        /// The handle a combined target's `b` is read from (#1070), shared.
        file_b: Option<Handle>,
    },
    ProjectOverlay {
        target: serde_json::Value,
        options: RenderOptions,
        latlon: Vec<f64>,
        ring_lengths: Vec<u32>,
    },
    ProjectContours {
        target: serde_json::Value,
        options: RenderOptions,
        interval: Option<f64>,
        file_b: Option<Handle>,
    },
    ProjectVectors {
        pair: VectorPair,
        options: RenderOptions,
    },
    ProbePixel {
        target: serde_json::Value,
        options: RenderOptions,
        px: u32,
        py: u32,
        file_b: Option<Handle>,
    },
    ZonalMean {
        target: serde_json::Value,
        file_b: Option<Handle>,
    },
    DecodeLine {
        line: serde_json::Value,
        options: Option<serde_json::Value>,
    },
    DecodeLineCombined {
        line: serde_json::Value,
        options: Option<serde_json::Value>,
    },
    /// A call that panics while it holds the GRIB value memo: what a test
    /// runs to see a panic rejected and the memo serve again.
    #[cfg(test)]
    PanicHoldingMemo,
    ExportCsv {
        field: serde_json::Value,
        format: String,
    },
    Decode {
        index: u32,
        options: Option<serde_json::Value>,
    },
    DecodeSlice {
        slice: serde_json::Value,
        options: Option<serde_json::Value>,
    },
    DecodeDisplay {
        index: u32,
        options: Option<serde_json::Value>,
    },
    RenderDisplayGrid {
        /// A copy of the grid as it was when the call was made: a `close` of
        /// it while this runs takes nothing from under the work.
        field: Box<DisplayGrid>,
        full_stats: Option<serde_json::Value>,
        options: RenderOptions,
    },
}

/// What one of the calls answers, as the synchronous method returns it.
type OffThreadResult = Either8<
    RenderedGrid,
    ProjectedOverlay,
    ProjectedVectors,
    Option<ProbeResult>,
    LineResult,
    Uint8Array,
    DecodedGrid,
    DisplayGrid,
>;

/// Argument `i`, or `undefined` when the call passed fewer.
fn arg<'a>(env: &'a Env, args: &[Unknown<'a>], i: usize) -> napi::Result<Unknown<'a>> {
    match args.get(i) {
        Some(a) => Ok(*a),
        None => ().into_unknown(env),
    }
}

/// Argument `i` as napi reads an optional parameter: `None` for a missing
/// argument, `undefined` or `null`.
fn optional<'a>(args: &[Unknown<'a>], i: usize) -> napi::Result<Option<Unknown<'a>>> {
    Ok(match args.get(i) {
        Some(a) if !matches!(a.get_type()?, ValueType::Undefined | ValueType::Null) => Some(*a),
        _ => None,
    })
}

impl OffThreadCall {
    /// Read `method`'s arguments as its synchronous method reads them.
    fn read(env: &Env, method: &str, args: &[Unknown<'_>]) -> Result<Self, RenderError> {
        let target = |i| target_with_file(env, arg(env, args, i)?, "target");
        let options =
            |i| strict_object_arg::<RenderOptions>(env, arg(env, args, i)?, "options object");
        Ok(match method {
            "renderGrid" => {
                let (target, file_b) = target(0)?;
                Self::RenderGrid {
                    target,
                    options: options(1)?,
                    file_b,
                }
            }
            "projectOverlay" => {
                // A combined target projects onto `a`'s grid, wherever `b` is
                // read.
                let ((target, _), options) = (target(0)?, options(1)?);
                let lines: crate::Polylines<'_> = object_arg(env, arg(env, args, 2)?, "polylines")?;
                Self::ProjectOverlay {
                    target,
                    options,
                    latlon: lines.latlon.to_vec(),
                    ring_lengths: lines.ring_lengths.to_vec(),
                }
            }
            "projectContours" => {
                let ((target, file_b), options) = (target(0)?, options(1)?);
                let spacing = optional(args, 2)?
                    .map(|s| strict_object_arg::<ContourSpacing>(env, s, "contour spacing"))
                    .transpose()?;
                Self::ProjectContours {
                    target,
                    options,
                    interval: spacing.and_then(|s| s.interval),
                    file_b,
                }
            }
            "projectVectors" => Self::ProjectVectors {
                pair: strict_object_arg(env, arg(env, args, 0)?, "vector pair")?,
                options: options(1)?,
            },
            "probePixel" => {
                let (target, file_b) = target(0)?;
                Self::ProbePixel {
                    target,
                    options: options(1)?,
                    px: u32::from_unknown(arg(env, args, 2)?)?,
                    py: u32::from_unknown(arg(env, args, 3)?)?,
                    file_b,
                }
            }
            "zonalMean" => {
                let (target, file_b) = target(0)?;
                Self::ZonalMean { target, file_b }
            }
            "decodeLine" => Self::DecodeLine {
                line: object_arg(env, arg(env, args, 0)?, "line")?,
                options: object_arg_or_absent(env, optional(args, 1)?, "options object")?,
            },
            "decodeLineCombined" => Self::DecodeLineCombined {
                line: object_arg(env, arg(env, args, 0)?, "combined line")?,
                options: object_arg_or_absent(env, optional(args, 1)?, "options object")?,
            },
            "exportCsv" => {
                let field = target_arg(env, arg(env, args, 0)?, "field")?;
                let format = String::from_unknown(arg(env, args, 1)?)?;
                Self::ExportCsv { field, format }
            }
            "decode" => Self::Decode {
                index: u32::from_unknown(arg(env, args, 0)?)?,
                options: object_arg_or_absent(env, optional(args, 1)?, "options object")?,
            },
            "decodeSlice" => Self::DecodeSlice {
                slice: object_arg(env, arg(env, args, 0)?, "slice")?,
                options: object_arg_or_absent(env, optional(args, 1)?, "options object")?,
            },
            "decodeDisplay" => Self::DecodeDisplay {
                index: u32::from_unknown(arg(env, args, 0)?)?,
                options: object_arg_or_absent(env, optional(args, 1)?, "options object")?,
            },
            "renderDisplayGrid" => {
                let field = ClassInstance::<DisplayGrid>::from_unknown(arg(env, args, 0)?)?;
                Self::RenderDisplayGrid {
                    field: Box::new((*field).clone()),
                    full_stats: object_arg_or_absent(env, optional(args, 1)?, "full-field stats")?,
                    options: options(2)?,
                }
            }
            other => {
                return Err(Error::invalid_option(format!(
                    "no call off the host's thread is named `{other}`"
                ))
                .into());
            }
        })
    }

    /// Run the call through its Rust twin.
    fn run(self, handle: &Handle) -> Result<OffThreadResult, RenderError> {
        use Either8 as R;
        Ok(match self {
            Self::RenderGrid {
                target,
                options,
                file_b,
            } => R::A(handle.render_grid_with(file_b.as_ref(), target, options)?),
            Self::ProjectOverlay {
                target,
                options,
                latlon,
                ring_lengths,
            } => R::B(handle.project_latlon(target, options, &latlon, &ring_lengths)?),
            Self::ProjectContours {
                target,
                options,
                interval,
                file_b,
            } => R::B(handle.project_contours_with(file_b.as_ref(), target, options, interval)?),
            Self::ProjectVectors { pair, options } => R::C(handle.project_vectors(pair, options)?),
            Self::ProbePixel {
                target,
                options,
                px,
                py,
                file_b,
            } => R::D(handle.probe_pixel_with(file_b.as_ref(), target, options, px, py)?),
            Self::ZonalMean { target, file_b } => {
                R::E(handle.zonal_mean_with(file_b.as_ref(), target)?)
            }
            Self::DecodeLine { line, options } => R::E(handle.decode_line(line, options)?),
            Self::DecodeLineCombined { line, options } => {
                R::E(handle.decode_line_combined(line, options)?)
            }
            Self::ExportCsv { field, format } => {
                R::F(Uint8Array::from(handle.export_csv(field, format)?))
            }
            Self::Decode { index, options } => R::G(handle.decode(index, options)?),
            Self::DecodeSlice { slice, options } => R::G(handle.decode_slice(slice, options)?),
            Self::DecodeDisplay { index, options } => R::H(handle.decode_display(index, options)?),
            Self::RenderDisplayGrid {
                field,
                full_stats,
                options,
            } => R::A(handle.render_display_grid(&field, full_stats, &options)?),
            #[cfg(test)]
            Self::PanicHoldingMemo => handle.panic_holding_value_memo(),
        })
    }
}

/// One call, run on a libuv pool thread under a flag the call's signal sets.
#[derive(Debug)]
pub struct OffThread {
    /// The handle's container, shared: a `close` while this runs frees
    /// nothing under it.
    handle: Handle,
    call: Option<OffThreadCall>,
    flag: CancelFlag,
    /// An `*Async` call's signal; `None` for `runOffThread`, whose signal
    /// napi watches.
    watch: Option<SignalWatch>,
}

/// An `*Async` call's `signal`, watched from the host's thread (#1085). Its
/// `abort` sets the call's flag, so the work stops at its next row or chunk;
/// the call then rejects with `signal.reason`.
///
/// The listener is added with `addEventListener` rather than napi's own
/// `AbortSignal`, which sets the signal's `onabort` over the caller's and
/// rejects a call that has not started with an error of its own, not the
/// reason. It is removed when the call settles, so a signal a caller keeps
/// for many calls holds none of them.
struct SignalWatch {
    signal: ObjectRef<false>,
    listener: FunctionRef<(), ()>,
}

impl std::fmt::Debug for SignalWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SignalWatch")
    }
}

/// `signal.addEventListener` or `signal.removeEventListener`, called with
/// `("abort", listener)`.
type EventListenerMethod<'env> =
    Function<'env, FnArgs<(&'env str, Function<'env, (), ()>)>, Unknown<'env>>;

impl SignalWatch {
    /// Listen for `signal`'s abort, which sets `flag`.
    fn listen(env: &Env, signal: Object<'_>, flag: CancelFlag) -> napi::Result<Self> {
        let listener = env.create_function_from_closure::<(), (), _>("abort", move |_| {
            flag.cancel();
            Ok(())
        })?;
        let add: EventListenerMethod<'_> = signal.get_named_property("addEventListener")?;
        add.apply(signal, ("abort", listener).into())?;
        Ok(Self {
            signal: signal.create_ref()?,
            listener: listener.create_ref()?,
        })
    }

    /// The signal's reason, when it has been aborted.
    fn reason<'env>(&self, env: &'env Env) -> napi::Result<Option<Unknown<'env>>> {
        let signal = self.signal.get_value(env)?;
        Ok(if is_aborted(&signal)? {
            Some(signal.get_named_property("reason")?)
        } else {
            None
        })
    }

    /// Stop listening, and let go of the signal.
    fn end(self, env: &Env) -> napi::Result<()> {
        let signal = self.signal.get_value(env)?;
        let listener = self.listener.borrow_back(env)?;
        let remove: EventListenerMethod<'_> = signal.get_named_property("removeEventListener")?;
        remove.apply(signal, ("abort", listener).into())?;
        self.signal.unref(env)
    }
}

/// Whether `signal.aborted` is `true`.
fn is_aborted(signal: &Object<'_>) -> napi::Result<bool> {
    let aborted: Unknown = signal.get_named_property("aborted")?;
    Ok(aborted.get_type()? == ValueType::Boolean && bool::from_unknown(aborted)?)
}

/// An `*Async` call's `asyncOptions`: `{ signal }`, where `signal` is an
/// `AbortSignal` or absent. Any other key, or a `signal` that is not one,
/// is refused as `invalid_option`, as the other option objects refuse a key
/// they do not take (#1075).
fn read_signal<'env>(
    async_options: Option<Unknown<'env>>,
) -> Result<Option<Object<'env>>, RenderError> {
    let Some(options) = async_options
        .filter(|o| !matches!(o.get_type(), Ok(ValueType::Undefined | ValueType::Null)))
    else {
        return Ok(None);
    };
    if options.get_type()? != ValueType::Object {
        return Err(Error::invalid_option("`asyncOptions` is not an object").into());
    }
    let options = Object::from_unknown(options)?;
    if let Some(key) = Object::keys(&options)?.iter().find(|key| *key != "signal") {
        return Err(Error::unknown_option(key, &["signal"]).into());
    }
    let signal: Unknown = options.get_named_property("signal")?;
    if matches!(signal.get_type()?, ValueType::Undefined | ValueType::Null) {
        return Ok(None);
    }
    let not_a_signal = || Error::invalid_option("`asyncOptions.signal` is not an AbortSignal");
    if signal.get_type()? != ValueType::Object {
        return Err(not_a_signal().into());
    }
    let signal = Object::from_unknown(signal)?;
    let aborted: Unknown = signal.get_named_property("aborted")?;
    let add: Unknown = signal.get_named_property("addEventListener")?;
    let remove: Unknown = signal.get_named_property("removeEventListener")?;
    if aborted.get_type()? != ValueType::Boolean
        || add.get_type()? != ValueType::Function
        || remove.get_type()? != ValueType::Function
    {
        return Err(not_a_signal().into());
    }
    Ok(Some(signal))
}

impl Task for OffThread {
    type Output = Result<OffThreadResult, RenderError>;
    type JsValue = OffThreadResult;

    fn compute(&mut self) -> napi::Result<Self::Output> {
        let call = self.call.take().expect("a task computes once");
        let (handle, flag) = (&self.handle, &self.flag);
        // A panic is this call's failure, not the extension host's: on a pool
        // thread nothing above would catch it, and the process would abort.
        Ok(catch_unwind(AssertUnwindSafe(|| {
            cancel::scope(flag, || {
                // Canceled while it waited for a thread: nothing to start.
                cancel::check().map_err(Error::from)?;
                call.run(handle)
            })
        }))
        .unwrap_or_else(|panic| {
            let why = panic
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".to_string());
            Err(napi::Error::from_reason(format!("the call panicked: {why}")).into())
        }))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> napi::Result<OffThreadResult> {
        // An `*Async` call whose signal aborted before it settled rejects
        // with the reason, whether the work stopped or had just ended.
        if let Some(watch) = &self.watch
            && let Some(reason) = watch.reason(&env)?
        {
            return Err(napi::Error::from(reason));
        }
        // Thrown here, on the host's thread, so the rejection is the error the
        // synchronous call throws, field for field.
        output.map_err(|e| e.throw(&env))
    }

    fn finally(self, env: Env) -> napi::Result<()> {
        match self.watch {
            Some(watch) => watch.end(&env),
            None => Ok(()),
        }
    }
}

/// What an `*Async` method hands back: the call, started, or a promise already
/// rejected.
type Started<'env> = Either<AsyncTask<OffThread>, Unknown<'env>>;

impl Handle {
    /// Start `method` with `args` as an `*Async` call (#1085), or reject.
    ///
    /// The arguments and `asyncOptions` are read first, on the host's thread,
    /// as the synchronous method reads them; a refusal rejects with the error
    /// it would throw. Then a signal already aborted rejects with its reason
    /// and starts nothing, and so does a closed handle, with `closed`.
    fn start_async<'env>(
        &self,
        env: &'env Env,
        method: &str,
        args: &[Unknown<'env>],
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        let reject = |value: Unknown<'env>| -> napi::Result<Started<'env>> {
            Ok(Either::B(
                PromiseRaw::<()>::reject(env, value)?.to_unknown(),
            ))
        };
        // The signal first: an aborted one rejects with its reason before
        // any argument is read, as the WHATWG rules ask.
        let signal = match read_signal(async_options) {
            Ok(signal) => signal,
            Err(e) => return reject(e.into_js(env)?),
        };
        if let Some(signal) = &signal
            && is_aborted(signal)?
        {
            return reject(signal.get_named_property("reason")?);
        }
        let call = match OffThreadCall::read(env, method, args) {
            Ok(call) => call,
            Err(e) => return reject(e.into_js(env)?),
        };
        let handle = match self.share() {
            Ok(handle) => handle,
            Err(e) => return reject(e.into_js(env)?),
        };
        let flag = CancelFlag::new();
        let watch = signal
            .map(|signal| SignalWatch::listen(env, signal, flag.clone()))
            .transpose()?;
        Ok(Either::A(AsyncTask::new(OffThread {
            handle,
            call: Some(call),
            flag,
            watch,
        })))
    }
}

/// `undefined` for an absent optional argument, so [`OffThreadCall::read`]
/// reads it as the synchronous method does.
fn or_undefined<'env>(env: &'env Env, value: Option<Unknown<'env>>) -> napi::Result<Unknown<'env>> {
    match value {
        Some(value) => Ok(value),
        None => ().into_unknown(env),
    }
}

#[napi]
impl Handle {
    /// Run one of the extension's long calls on a libuv pool thread (#1527):
    /// `method` names it (`renderGrid`, `projectOverlay`, `projectContours`,
    /// `projectVectors`, `probePixel`, `zonalMean`, `decodeLine`,
    /// `decodeLineCombined` or `exportCsv`), and `args` are the arguments the
    /// synchronous method takes. The promise settles as that call returns or
    /// throws. An abort of `signal` stops the work at its next row or chunk;
    /// the caller rejects on the abort itself, since work that has started
    /// still settles.
    ///
    /// Internal to the extension; not the `*Async` layer #1085 reserves.
    #[napi(
        js_name = "runOffThread",
        ts_args_type = "method: string, args: unknown[], signal?: AbortSignal | null",
        ts_return_type = "Promise<unknown>"
    )]
    pub fn run_off_thread_for_js(
        &self,
        env: Env,
        method: String,
        args: Vec<Unknown<'_>>,
        signal: Option<Unknown<'_>>,
    ) -> napi::Result<AsyncTask<OffThread>> {
        let throw = |e: RenderError| e.throw(&env);
        if !RUN_OFF_THREAD.contains(&method.as_str()) {
            return Err(throw(
                Error::invalid_option(format!(
                    "`runOffThread` runs renderGrid, projectOverlay, projectContours, \
                     projectVectors, probePixel, zonalMean, decodeLine, decodeLineCombined \
                     or exportCsv, not `{method}`"
                ))
                .into(),
            ));
        }
        let call = OffThreadCall::read(&env, &method, &args).map_err(throw)?;
        let handle = self.share().map_err(throw)?;
        let flag = CancelFlag::new();
        let signal = match signal {
            Some(signal) => {
                // A signal aborted already never fires `abort` again, so the
                // work is canceled before it starts.
                let aborted: Unknown = signal.coerce_to_object()?.get_named_property("aborted")?;
                if aborted.get_type()? == ValueType::Boolean && bool::from_unknown(aborted)? {
                    flag.cancel();
                }
                let signal = AbortSignal::from_unknown(signal)?;
                let set = flag.clone();
                signal.on_abort(move || set.cancel());
                Some(signal)
            }
            None => None,
        };
        Ok(AsyncTask::with_optional_signal(
            OffThread {
                handle,
                call: Some(call),
                flag,
                watch: None,
            },
            signal,
        ))
    }
}

/// The `*Async` methods (#1085): each synchronous long call, run on a libuv
/// pool thread, with the same arguments and then `asyncOptions`.
#[napi]
impl Handle {
    /// `decode`, run on a libuv pool thread. Resolves to what `decode` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "decodeAsync",
        ts_args_type = "index: number, options?: DecodeOptions | null, asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<DecodedGrid>"
    )]
    pub fn decode_async<'env>(
        &self,
        env: &'env Env,
        index: Unknown<'env>,
        options: Option<Unknown<'env>>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(
            env,
            "decode",
            &[index, or_undefined(env, options)?],
            async_options,
        )
    }

    /// `decodeSlice`, run on a libuv pool thread. Resolves to what `decodeSlice` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "decodeSliceAsync",
        ts_args_type = "slice: SliceRequest, options?: DecodeOptions | null, asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<DecodedGrid>"
    )]
    pub fn decode_slice_async<'env>(
        &self,
        env: &'env Env,
        slice: Unknown<'env>,
        options: Option<Unknown<'env>>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(
            env,
            "decodeSlice",
            &[slice, or_undefined(env, options)?],
            async_options,
        )
    }

    /// `decodeLine`, run on a libuv pool thread. Resolves to what `decodeLine` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "decodeLineAsync",
        ts_args_type = "line: LineRequest, options?: DecodeOptions | null, asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<LineResult>"
    )]
    pub fn decode_line_async<'env>(
        &self,
        env: &'env Env,
        line: Unknown<'env>,
        options: Option<Unknown<'env>>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(
            env,
            "decodeLine",
            &[line, or_undefined(env, options)?],
            async_options,
        )
    }

    /// `decodeLineCombined`, run on a libuv pool thread. Resolves to what `decodeLineCombined` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "decodeLineCombinedAsync",
        ts_args_type = "line: CombinedLines, options?: DecodeOptions | null, asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<LineResult>"
    )]
    pub fn decode_line_combined_async<'env>(
        &self,
        env: &'env Env,
        line: Unknown<'env>,
        options: Option<Unknown<'env>>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(
            env,
            "decodeLineCombined",
            &[line, or_undefined(env, options)?],
            async_options,
        )
    }

    /// `decodeDisplay`, run on a libuv pool thread. Resolves to what `decodeDisplay` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "decodeDisplayAsync",
        ts_args_type = "index: number, options?: DisplayDecodeOptions | null, asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<DisplayGrid>"
    )]
    pub fn decode_display_async<'env>(
        &self,
        env: &'env Env,
        index: Unknown<'env>,
        options: Option<Unknown<'env>>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(
            env,
            "decodeDisplay",
            &[index, or_undefined(env, options)?],
            async_options,
        )
    }

    /// `renderGrid`, run on a libuv pool thread. Resolves to what `renderGrid` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "renderGridAsync",
        ts_args_type = "target: GridTarget, options: RenderOptions, asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<RenderedGrid>"
    )]
    pub fn render_grid_async<'env>(
        &self,
        env: &'env Env,
        target: Unknown<'env>,
        options: Unknown<'env>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(env, "renderGrid", &[target, options], async_options)
    }

    /// `renderDisplayGrid`, run on a libuv pool thread, on a copy of `field` taken when
    /// the call is made: a `close()` of `field` while it runs changes nothing. Resolves to what `renderDisplayGrid` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "renderDisplayGridAsync",
        ts_args_type = "field: DisplayGrid, fullStats: Stats | null, options: RenderOptions, asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<RenderedGrid>"
    )]
    pub fn render_display_grid_async<'env>(
        &self,
        env: &'env Env,
        field: Unknown<'env>,
        full_stats: Unknown<'env>,
        options: Unknown<'env>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(
            env,
            "renderDisplayGrid",
            &[field, full_stats, options],
            async_options,
        )
    }

    /// `projectOverlay`, run on a libuv pool thread. Resolves to what `projectOverlay` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "projectOverlayAsync",
        ts_args_type = "target: GridTarget, options: RenderOptions, lines: Polylines, asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<ProjectedOverlay>"
    )]
    pub fn project_overlay_async<'env>(
        &self,
        env: &'env Env,
        target: Unknown<'env>,
        options: Unknown<'env>,
        lines: Unknown<'env>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(
            env,
            "projectOverlay",
            &[target, options, lines],
            async_options,
        )
    }

    /// `projectContours`, run on a libuv pool thread. Resolves to what `projectContours` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "projectContoursAsync",
        ts_args_type = "target: GridTarget, options: RenderOptions, spacing?: ContourSpacing | undefined | null, asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<ProjectedOverlay>"
    )]
    pub fn project_contours_async<'env>(
        &self,
        env: &'env Env,
        target: Unknown<'env>,
        options: Unknown<'env>,
        spacing: Option<Unknown<'env>>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(
            env,
            "projectContours",
            &[target, options, or_undefined(env, spacing)?],
            async_options,
        )
    }

    /// `projectVectors`, run on a libuv pool thread. Resolves to what `projectVectors` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "projectVectorsAsync",
        ts_args_type = "pair: VectorPair, options: RenderOptions, asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<ProjectedVectors>"
    )]
    pub fn project_vectors_async<'env>(
        &self,
        env: &'env Env,
        pair: Unknown<'env>,
        options: Unknown<'env>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(env, "projectVectors", &[pair, options], async_options)
    }

    /// `probePixel`, run on a libuv pool thread. Resolves to what `probePixel` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "probePixelAsync",
        ts_args_type = "target: GridTarget, options: RenderOptions, px: number, py: number, asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<ProbeResult | null>"
    )]
    pub fn probe_pixel_async<'env>(
        &self,
        env: &'env Env,
        target: Unknown<'env>,
        options: Unknown<'env>,
        px: Unknown<'env>,
        py: Unknown<'env>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(env, "probePixel", &[target, options, px, py], async_options)
    }

    /// `zonalMean`, run on a libuv pool thread. Resolves to what `zonalMean` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "zonalMeanAsync",
        ts_args_type = "target: GridTarget, asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<LineResult>"
    )]
    pub fn zonal_mean_async<'env>(
        &self,
        env: &'env Env,
        target: Unknown<'env>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(env, "zonalMean", &[target], async_options)
    }

    /// `exportCsv`, run on a libuv pool thread. Resolves to what `exportCsv` returns, and
    /// rejects with what it throws; see `AsyncOptions` for `signal` (#1085).
    #[napi(
        js_name = "exportCsvAsync",
        ts_args_type = "field: GridField, format: \"matrix\" | \"long\", asyncOptions?: AsyncOptions | null",
        ts_return_type = "Promise<Uint8Array>"
    )]
    pub fn export_csv_async<'env>(
        &self,
        env: &'env Env,
        field: Unknown<'env>,
        format: Unknown<'env>,
        async_options: Option<Unknown<'env>>,
    ) -> napi::Result<Started<'env>> {
        self.start_async(env, "exportCsv", &[field, format], async_options)
    }
}

/// Run a call as the pool thread would, for a test: read nothing from
/// JavaScript, and give back what `compute` hands to `resolve`.
#[cfg(test)]
pub(crate) fn run_for_test(
    handle: &Handle,
    method: &str,
    target: serde_json::Value,
    options: RenderOptions,
    flag: &CancelFlag,
) -> Result<OffThreadResult, RenderError> {
    let call = match method {
        "renderGrid" => OffThreadCall::RenderGrid {
            target,
            options,
            file_b: None,
        },
        "zonalMean" => OffThreadCall::ZonalMean {
            target,
            file_b: None,
        },
        other => panic!("no test call for {other}"),
    };
    let mut task = OffThread {
        handle: handle.share()?,
        call: Some(call),
        flag: flag.clone(),
        watch: None,
    };
    task.compute().expect("compute never fails itself")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gfs() -> Handle {
        let bytes =
            std::fs::read("../fieldglass-grib2/tests/fixtures/gfs_c255_latlon.grib2").unwrap();
        Handle::from_vec(bytes).unwrap()
    }

    fn equirect() -> RenderOptions {
        crate::netcdf_slice_tests::opts("equirectangular")
    }

    fn code(e: &RenderError) -> Option<&'static str> {
        match e {
            RenderError::Api(e) => Some(e.code()),
            RenderError::Napi(_) => None,
        }
    }

    #[test]
    fn a_task_answers_as_the_twin_does() {
        let handle = gfs();
        let direct = handle
            .render_grid(serde_json::json!(0), equirect())
            .unwrap();
        let Either8::A(off) = run_for_test(
            &handle,
            "renderGrid",
            serde_json::json!(0),
            equirect(),
            &CancelFlag::new(),
        )
        .unwrap() else {
            panic!("a grid");
        };
        assert_eq!(off.rgba.to_vec(), direct.rgba.to_vec());
        assert_eq!((off.width, off.height), (direct.width, direct.height));
    }

    #[test]
    fn a_set_flag_fails_the_task_as_canceled_and_harms_nothing() {
        let handle = gfs();
        let flag = CancelFlag::new();
        flag.cancel();
        let e = run_for_test(
            &handle,
            "renderGrid",
            serde_json::json!(0),
            equirect(),
            &flag,
        )
        .err()
        .expect("canceled");
        assert_eq!(code(&e), Some("canceled"));
        // The handle draws as before, and the kept plan is a whole one.
        handle
            .render_grid(serde_json::json!(0), equirect())
            .unwrap();
    }

    #[test]
    fn a_refusal_keeps_its_code() {
        let handle = gfs();
        let e = run_for_test(
            &handle,
            "renderGrid",
            serde_json::json!(99),
            equirect(),
            &CancelFlag::new(),
        )
        .err()
        .expect("no message 99");
        let direct = handle
            .render_grid(serde_json::json!(99), equirect())
            .expect_err("no message 99");
        assert_eq!(code(&e), code(&direct));
    }

    /// A close while the call runs frees nothing under it: the task holds
    /// its own share of the container.
    #[test]
    fn a_task_outlives_a_close() {
        let handle = gfs();
        let mut task = OffThread {
            handle: handle.share().unwrap(),
            call: Some(OffThreadCall::ZonalMean {
                target: serde_json::json!(0),
                file_b: None,
            }),
            flag: CancelFlag::new(),
            watch: None,
        };
        handle.close();
        assert!(task.compute().unwrap().is_ok());
    }

    /// A panic in the work rejects its own call. The memo it left poisoned
    /// is emptied and serves the next call, rather than panicking it.
    #[test]
    fn a_panic_rejects_its_call_and_the_next_call_works() {
        let handle = gfs();
        let before = handle
            .render_grid(serde_json::json!(0), equirect())
            .unwrap();
        assert_eq!(handle.grib_decodes_made(), 1);
        let mut task = OffThread {
            handle: handle.share().unwrap(),
            call: Some(OffThreadCall::PanicHoldingMemo),
            flag: CancelFlag::new(),
            watch: None,
        };
        let e = task
            .compute()
            .expect("compute never fails itself")
            .err()
            .expect("the panic");
        assert_eq!(code(&e), None);
        assert!(e.to_string().contains("the call panicked"), "{e}");

        let after = handle
            .render_grid(serde_json::json!(0), equirect())
            .expect("draws after the panic");
        assert_eq!(after.rgba.to_vec(), before.rgba.to_vec());
        // Decoded again: the poisoned memo was emptied, not trusted.
        assert_eq!(handle.grib_decodes_made(), 2);
        assert_eq!(handle.memo_len(), 1);
    }

    #[test]
    fn a_task_is_send() {
        fn send<T: Send>() {}
        send::<OffThread>();
    }
}
