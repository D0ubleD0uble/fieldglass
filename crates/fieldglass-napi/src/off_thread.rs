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
//! This is not the reserved `*Async` layer of #1085, which the browser module
//! and this addon are to share: it is the extension's, and internal.

use std::panic::{AssertUnwindSafe, catch_unwind};

use fieldglass::Error;
use fieldglass::cancel::{self, CancelFlag};
use napi::bindgen_prelude::JsObjectValue;
use napi::bindgen_prelude::{
    AbortSignal, AsyncTask, Either6, FromNapiValue, ToNapiValue, Uint8Array, Unknown,
};
use napi::{Env, JsValue, Task, ValueType};
use napi_derive::napi;

use crate::handle::{
    object_arg, object_arg_or_absent, strict_object_arg, target_arg, target_with_file,
};
use crate::{
    ContourSpacing, Handle, LineResult, ProbeResult, ProjectedOverlay, ProjectedVectors,
    RenderError, RenderOptions, RenderedGrid, VectorPair,
};

/// One of the nine long calls, with its arguments read on the host's thread.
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
}

/// What one of the calls answers, as the synchronous method returns it.
type OffThreadResult = Either6<
    RenderedGrid,
    ProjectedOverlay,
    ProjectedVectors,
    Option<ProbeResult>,
    LineResult,
    Uint8Array,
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
            other => {
                return Err(Error::invalid_option(format!(
                    "`runOffThread` runs renderGrid, projectOverlay, projectContours, \
                     projectVectors, probePixel, zonalMean, decodeLine, decodeLineCombined \
                     or exportCsv, not `{other}`"
                ))
                .into());
            }
        })
    }

    /// Run the call through its Rust twin.
    fn run(self, handle: &Handle) -> Result<OffThreadResult, RenderError> {
        use Either6 as R;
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
            cancel::scope(flag, || call.run(handle))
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
        // Thrown here, on the host's thread, so the rejection is the error the
        // synchronous call throws, field for field.
        output.map_err(|e| e.throw(&env))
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
            },
            signal,
        ))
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
        let Either6::A(off) = run_for_test(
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
