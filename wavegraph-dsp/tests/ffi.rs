//! Exercise C entry points under Rust's pointer and lifetime checks, including Miri.

use core::{ffi::c_void, mem::MaybeUninit, ptr, slice};
use wavegraph_dsp::ffi::{
    WG_DSP_MESSAGE, WG_DSP_SIGNAL, WgDspContext, WgDspEvent, WgDspEvents, WgDspProcessor,
    WgDspProgram, WgDspRender, WgDspStatus, wg_dsp_program_align, wg_dsp_program_buses,
    wg_dsp_program_deinit, wg_dsp_program_init, wg_dsp_program_size, wg_dsp_render_f32,
};

#[derive(Default)]
struct Source {
    phase: f32,
    level: f32,
    calls: usize,
    accepted: usize,
}

#[derive(Default)]
struct Sink {
    calls: usize,
    last: Option<(u8, usize, usize, f32)>,
}

unsafe extern "C" fn source(user: *mut c_void, context: *const WgDspContext) {
    // SAFETY: This test supplies a Source and uses the callback's borrowed
    // context only until it returns. The two output planes are disjoint.
    let (source, context, left, right, events) = unsafe {
        let context = &*context;
        (
            &mut *user.cast::<Source>(),
            context,
            slice::from_raw_parts_mut(*context.outputs, context.frames),
            slice::from_raw_parts_mut(*context.outputs.add(1), context.frames),
            if context.event_count == 0 {
                &[][..]
            } else {
                slice::from_raw_parts(context.events, context.event_count)
            },
        )
    };
    source.calls = source.calls.saturating_add(1);
    let mut next = 0;
    for frame in 0..=context.frames {
        while events.get(next).is_some_and(|event| event.frame == frame) {
            // SAFETY: Each test event carries an initialized f32 which remains
            // alive until this render returns. We copy it, retaining no pointer.
            source.level = unsafe { *events[next].message.cast::<f32>() };
            let payload = source.level;
            let emitted = WgDspEvent {
                frame,
                port: 1,
                message: ptr::from_ref(&payload).cast(),
            };
            // SAFETY: Both the descriptor and payload are alive for this
            // synchronous call. The sink must copy them before returning.
            let accepted = unsafe { (context.emit)(context.emit_context, &emitted) };
            source.accepted = source.accepted.saturating_add(usize::from(accepted));
            next = next.saturating_add(1);
        }
        if frame == context.frames {
            break;
        }
        left[frame] = source.phase;
        right[frame] = source.level;
        source.phase += 0.125;
    }
}

unsafe extern "C" fn sum(user: *mut c_void, context: *const WgDspContext) {
    // SAFETY: The test supplies the counter; all planes come from the callback
    // context and are borrowed only here. Input planes do not overlap output.
    let (calls, left, right, output) = unsafe {
        let context = &*context;
        (
            &mut *user.cast::<usize>(),
            slice::from_raw_parts(*context.inputs, context.frames),
            slice::from_raw_parts(*context.inputs.add(1), context.frames),
            slice::from_raw_parts_mut(*context.outputs, context.frames),
        )
    };
    *calls = calls.saturating_add(1);
    for ((output, left), right) in output.iter_mut().zip(left).zip(right) {
        *output = left + right;
    }
}

unsafe extern "C" fn receive(user: *mut c_void, object: u8, event: *const WgDspEvent) -> u8 {
    // SAFETY: The test supplies exclusive Sink state. Emission is synchronous,
    // so the descriptor and the source callback's stack payload are still live.
    let (sink, event, payload) = unsafe {
        let event = &*event;
        (
            &mut *user.cast::<Sink>(),
            event,
            *event.message.cast::<f32>(),
        )
    };
    sink.calls = sink.calls.saturating_add(1);
    sink.last = Some((object, event.frame, event.port, payload));
    1
}

#[test]
fn borrowed_callbacks_and_events_do_not_escape_a_render() {
    let code = [
        1, // Version.
        1, 0, 0, 2, // Source -> buses 0, 1.
        1, 1, 2, 1, 0, 1, // Sum(buses 0, 1) -> bus 2.
    ];
    let mut storage = MaybeUninit::<WgDspProgram<'_>>::uninit();
    let mut output = MaybeUninit::<*mut WgDspProgram<'_>>::uninit();
    let storage_len = size_of::<WgDspProgram<'_>>();
    assert_eq!(wg_dsp_program_size(), storage_len);
    assert_eq!(wg_dsp_program_align(), align_of::<WgDspProgram<'_>>());
    // SAFETY: Properly aligned, uninitialized program and output storage are
    // disjoint from code, which remains immutable until the final deinit.
    assert_eq!(
        unsafe {
            wg_dsp_program_init(
                storage.as_mut_ptr().cast(),
                storage_len,
                code.as_ptr(),
                code.len(),
                output.as_mut_ptr(),
            )
        },
        WgDspStatus::Ok
    );
    // SAFETY: Successful init wrote the handle without reading the output first.
    let program = unsafe { output.assume_init() };
    let mut buses = MaybeUninit::<usize>::uninit();
    // SAFETY: The live handle and writable uninitialized output are disjoint.
    assert_eq!(
        unsafe { wg_dsp_program_buses(program, buses.as_mut_ptr()) },
        WgDspStatus::Ok
    );
    // SAFETY: A successful query initialized the output parameter.
    assert_eq!(unsafe { buses.assume_init() }, 3);

    let mut source_state = Source {
        level: 0.25,
        ..Source::default()
    };
    let mut sum_calls = 0usize;
    let mut sink = Sink::default();
    for frames in [3, 2, 0] {
        // These arrays, processor descriptors, and callback state pointers are
        // rebuilt every time. Their previous storage must not be used again.
        let source_inlets = [WG_DSP_MESSAGE];
        let source_outlets = [WG_DSP_SIGNAL, WG_DSP_MESSAGE, WG_DSP_SIGNAL];
        let sum_inlets = [WG_DSP_SIGNAL, WG_DSP_MESSAGE, WG_DSP_SIGNAL];
        let sum_outlets = [WG_DSP_SIGNAL];
        let processors = [
            WgDspProcessor {
                user: ptr::from_mut(&mut source_state).cast(),
                inlets: source_inlets.as_ptr(),
                inlet_count: source_inlets.len(),
                outlets: source_outlets.as_ptr(),
                outlet_count: source_outlets.len(),
                process: Some(source),
            },
            WgDspProcessor {
                user: ptr::from_mut(&mut sum_calls).cast(),
                inlets: sum_inlets.as_ptr(),
                inlet_count: sum_inlets.len(),
                outlets: sum_outlets.as_ptr(),
                outlet_count: sum_outlets.len(),
                process: Some(sum),
            },
        ];
        let mut samples = [0.0; 9];
        let mut render = WgDspRender {
            processors: processors.as_ptr(),
            processor_count: processors.len(),
            samples: if frames == 0 {
                ptr::null_mut()
            } else {
                samples.as_mut_ptr()
            },
            sample_count: if frames == 0 { 0 } else { samples.len() },
            frames,
            events: ptr::null(),
            event_list_count: 0,
            sink: Some(receive),
            sink_context: ptr::from_mut(&mut sink).cast(),
        };
        if frames == 2 {
            // The previous iteration's event array, payload and descriptors
            // have expired. No reference or dereference may survive from them.
            // SAFETY: All active buffers/metadata are disjoint and live; there
            // are no events. Callback state is accessed only by the callbacks.
            assert_eq!(
                unsafe { wg_dsp_render_f32(program, &render) },
                WgDspStatus::Ok
            );
            assert_eq!(&samples[..6], &[0.375, 0.5, 0.5, 0.5, 0.875, 1.0]);
            assert_eq!(&samples[6..], &[0.0; 3]);
            assert_eq!(sink.calls, 1);
        } else {
            let payload = if frames == 0 { 0.75f32 } else { 0.5f32 };
            let event = WgDspEvent {
                frame: usize::from(frames != 0),
                port: 0,
                message: ptr::from_ref(&payload).cast(),
            };
            let events = WgDspEvents {
                data: &event,
                len: 1,
            };
            render.events = &events;
            render.event_list_count = 1;
            // SAFETY: Metadata, event payload and buffers are alive and
            // disjoint for this call. Null samples describe zero elements.
            assert_eq!(
                unsafe { wg_dsp_render_f32(program, &render) },
                WgDspStatus::Ok
            );
            assert_eq!(sink.last, Some((0, event.frame, 1, payload)));
            if frames == 3 {
                assert_eq!(
                    samples,
                    [0.0, 0.125, 0.25, 0.25, 0.5, 0.5, 0.25, 0.625, 0.75]
                );
            } else {
                assert_eq!(samples, [0.0; 9]);
            }
        }
    }
    assert_eq!(source_state.calls, 3);
    assert_eq!(source_state.phase, 0.625);
    assert_eq!(source_state.level, 0.75);
    assert_eq!(source_state.accepted, 2);
    assert_eq!(sum_calls, 3);
    assert_eq!(sink.calls, 2);
    // SAFETY: The handle is still live and exclusively accessible. Code and
    // storage remain alive until after this call; no old handle is used again.
    assert_eq!(unsafe { wg_dsp_program_deinit(program) }, WgDspStatus::Ok);
}
