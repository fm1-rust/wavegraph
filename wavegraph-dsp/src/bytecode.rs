//! A bounded interpreter for compiled, feed-forward signal graphs.
//!
//! [`wavegraph_core::bytecode`] defines the wire format and the [`Op`] enum
//! re-exported here. Each instruction appends its outputs to the table of
//! mono buses.
//!
//! Object indices name instances supplied by the application. Control messages
//! use the patch's Rust payload type and are delivered separately from this
//! instruction stream.
//!
//! # Compiling a `.wg` patch
//!
//! [`wavegraph-compiler`] compiles WaveGraph Language source into this wire
//! format. Its [`compile`] function takes the source text and a catalog of
//! native processor types and their named signal ports. Given an `input`
//! source with an `out` outlet, this patch sends the signal to the left
//! channel at full gain and to the right channel at half gain.
//!
//! ```text
//! node source input
//! gain half source.out 64
//! output left source.out
//! output right half.out
//! ```
//!
//! To run the returned [`CompiledPatch`], decode its `bytecode` with
//! [`Program::decode`]. Create a [`Process`] instance for each entry in
//! `nodes` and pass the instances to [`Program::bind`] in that order. Use
//! [`Program::buses`] to size the buffer table for [`Patch::render`]. After
//! each block, `outputs` identifies the buffers for the left and right channels.
//!
//! Compilation uses `alloc` and can run ahead of time on a host. An embedded
//! target can bind and render the compiled patch without a heap.
//!
//! [`wavegraph-compiler`]: https://docs.rs/wavegraph-compiler/
//! [`compile`]: https://docs.rs/wavegraph-compiler/latest/wavegraph_compiler/fn.compile.html
//! [`CompiledPatch`]: https://docs.rs/wavegraph-compiler/latest/wavegraph_compiler/struct.CompiledPatch.html

use crate::{Event, Port, Process, ProcessContext, dsp::Dsp};
use core::{fmt, marker::PhantomData};
use heapless::Vec;

pub use wavegraph_core::bytecode::{DecodeError, Op, VERSION};

/// Indicates which part of a program or render request could not be accepted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// Missing or unsupported version byte.
    Version,
    /// Unknown opcode or incomplete operands.
    Instruction(DecodeError),
    /// The program exceeds an instruction, bus, or per-object port limit.
    Capacity,
    /// A source refers to a bus which has not yet been produced.
    Bus,
    /// An object is absent or called more than once per block.
    Object,
    /// The declared signal arity differs from the object's port layout.
    Ports,
    /// Too few signal buffers were supplied, or a buffer has the wrong length.
    Buffers,
    /// An input event has an invalid destination, frame offset, or order.
    Event,
}

/// A decoded, feed-forward block schedule. It can be prepared while another
/// program plays. `OPS` bounds the stored instructions. `PORTS` bounds the
/// signal inlets and outlets per object independently.
#[derive(Debug)]
pub struct Program<'code, const OPS: usize, const PORTS: usize = 8> {
    ops: Vec<Op<'code>, OPS>,
    buses: usize,
}

impl<'code, const OPS: usize, const PORTS: usize> Program<'code, OPS, PORTS> {
    /// Decode the wire format and validate its routing and resource bounds.
    ///
    /// # Errors
    /// Returns an error for invalid bytecode or exceeded capacities. Wire
    /// indices address up to 256 objects and 256 signal buses.
    pub fn decode(code: &'code [u8]) -> Result<Self, Error> {
        let Some((&VERSION, mut code)) = code.split_first() else {
            return Err(Error::Version);
        };
        let mut ops = Vec::new();
        let mut buses: usize = 0;
        let mut called = [false; 256];
        while !code.is_empty() {
            let (op, next) = Op::decode(code).map_err(Error::Instruction)?;
            code = next;
            let produced = match op {
                Op::Call {
                    object,
                    inputs,
                    outputs,
                } => {
                    if core::mem::replace(&mut called[usize::from(object)], true) {
                        return Err(Error::Object);
                    }
                    let outputs = usize::from(outputs);
                    if inputs.len() > PORTS || outputs > PORTS {
                        return Err(Error::Capacity);
                    }
                    if inputs.iter().any(|&bus| usize::from(bus) >= buses) {
                        return Err(Error::Bus);
                    }
                    outputs
                }
                Op::Gain { input, .. } => {
                    if usize::from(input) >= buses {
                        return Err(Error::Bus);
                    }
                    1
                }
                Op::Mix { left, right } => {
                    if usize::from(left.max(right)) >= buses {
                        return Err(Error::Bus);
                    }
                    1
                }
            };
            buses = buses.saturating_add(produced);
            if buses > 256 {
                return Err(Error::Capacity);
            }
            ops.push(op).map_err(|_| Error::Capacity)?;
        }
        Ok(Self { ops, buses })
    }

    /// Number of mono block buffers required by this program.
    #[must_use]
    pub fn buses(&self) -> usize {
        self.buses
    }

    /// Bind application-owned processor instances to the program's object indices.
    ///
    /// # Errors
    /// Returns [`Error::Object`] for missing instances and [`Error::Ports`] for
    /// signal layouts that disagree with the bytecode.
    pub fn bind<'run, 'node, M, S>(
        &'run self,
        objects: &'run mut [&'node mut dyn Process<M, S>],
    ) -> Result<Patch<'run, 'node, M, S, PORTS>, Error> {
        self.bind_nodes(objects)
    }

    /// Bind nodes while retaining their concrete type or trait-object bounds.
    /// For example, a table of `dyn Process<M, S> + Send` produces a `Send`
    /// patch that can be handed to an audio task.
    ///
    /// # Errors
    /// Returns the same object and port errors as [`Self::bind`].
    pub fn bind_nodes<'run, 'node, M, S, P: Process<M, S> + ?Sized>(
        &'run self,
        objects: &'run mut [&'node mut P],
    ) -> Result<Patch<'run, 'node, M, S, PORTS, P>, Error> {
        self.check_objects(objects)?;
        Ok(Patch {
            ops: &self.ops,
            buses: self.buses,
            objects,
            format: PhantomData,
        })
    }

    fn check_objects<M, S, P: Process<M, S> + ?Sized>(
        &self,
        objects: &[&mut P],
    ) -> Result<(), Error> {
        for op in &self.ops {
            if let Op::Call {
                object,
                inputs,
                outputs,
            } = op
            {
                let node = objects.get(usize::from(*object)).ok_or(Error::Object)?;
                let signals = |ports: &[Port]| ports.iter().filter(|&&p| p == Port::Signal).count();
                if inputs.len() != signals(node.inlets())
                    || usize::from(*outputs) != signals(node.outlets())
                {
                    return Err(Error::Ports);
                }
            }
        }
        Ok(())
    }
}

/// A decoded schedule bound to the stateful objects it will render.
pub struct Patch<'run, 'node, M, S, const PORTS: usize, P: ?Sized = dyn Process<M, S> + 'node> {
    ops: &'run [Op<'run>],
    buses: usize,
    objects: &'run mut [&'node mut P],
    // Messages and samples are borrowed only during render.
    format: PhantomData<fn(M, S)>,
}

impl<M, S, const PORTS: usize, P: ?Sized> fmt::Debug for Patch<'_, '_, M, S, PORTS, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Patch")
            .field("instructions", &self.ops.len())
            .field("buses", &self.buses)
            .finish_non_exhaustive()
    }
}

impl<'run, M, S, const PORTS: usize, P: Process<M, S> + ?Sized> Patch<'run, '_, M, S, PORTS, P> {
    /// Switch schedules between blocks, retaining every object's state.
    ///
    /// # Errors
    /// If the program needs more than `available_buses` or the object layouts
    /// are incompatible, the current schedule remains active.
    pub fn replace<const OPS: usize>(
        &mut self,
        program: &'run Program<'_, OPS, PORTS>,
        available_buses: usize,
    ) -> Result<(), Error> {
        if program.buses > available_buses {
            return Err(Error::Buffers);
        }
        program.check_objects(self.objects)?;
        self.ops = &program.ops;
        self.buses = program.buses;
        Ok(())
    }

    /// Render one block into caller-owned mono buses. The host chooses which
    /// bus to send to each physical output. `events[i]` belongs to object
    /// `i`; omitted trailing lists are empty. The `emit` sink receives the
    /// emitting object's index and its unmodified local outlet event. The
    /// host bounds the number of input events per block and the work in its
    /// event sink to fit its audio deadline.
    ///
    /// # Errors
    /// Invalid events, events addressed to inactive objects, and insufficient
    /// buffers are rejected before processing
    /// any object or writing any output.
    pub fn render<const FRAMES: usize>(
        &mut self,
        dsp: &mut impl Dsp<S>,
        buffers: &mut [[S; FRAMES]],
        events: &[&[Event<M>]],
        emit: impl FnMut(u8, Event<M>) -> Result<(), Event<M>>,
    ) -> Result<(), Error> {
        if buffers.len() < self.buses {
            return Err(Error::Buffers);
        }
        self.render_buffers(dsp, buffers, FRAMES, events, emit)
    }

    /// Render one block into borrowed mono slices of a runtime-selected length.
    ///
    /// Each of the first [`Program::buses`] buffers must contain exactly
    /// `frames` samples. Additional buffers are ignored. This permits hosts
    /// with varying callback sizes to reuse a decoded program and its objects
    /// without allocating or fixing a block size at compile time.
    ///
    /// Events and their sink have the same semantics as [`Self::render`]. A
    /// zero-frame block delivers events at offset zero without advancing audio.
    /// The explicit frame count also supports programs with no signal buses.
    ///
    /// # Errors
    /// Missing buffers, mismatched buffer lengths, and invalid events are
    /// rejected before processing any object or writing any output.
    pub fn render_slices(
        &mut self,
        dsp: &mut impl Dsp<S>,
        buffers: &mut [&mut [S]],
        frames: usize,
        events: &[&[Event<M>]],
        emit: impl FnMut(u8, Event<M>) -> Result<(), Event<M>>,
    ) -> Result<(), Error> {
        if buffers.len() < self.buses || buffers[..self.buses].iter().any(|bus| bus.len() != frames)
        {
            return Err(Error::Buffers);
        }
        self.render_buffers(dsp, buffers, frames, events, emit)
    }

    fn render_buffers<B: AsRef<[S]> + AsMut<[S]>>(
        &mut self,
        dsp: &mut impl Dsp<S>,
        buffers: &mut [B],
        frames: usize,
        events: &[&[Event<M>]],
        mut emit: impl FnMut(u8, Event<M>) -> Result<(), Event<M>>,
    ) -> Result<(), Error> {
        self.check_events(frames, events)?;

        let mut used = 0;
        for op in self.ops {
            let (ready, free) = buffers.split_at_mut(used);
            let produced = match *op {
                Op::Call {
                    object,
                    inputs,
                    outputs,
                } => {
                    let inputs: Vec<_, PORTS> = inputs
                        .iter()
                        .map(|&bus| ready[usize::from(bus)].as_ref())
                        .collect();
                    let count = usize::from(outputs);
                    let mut outputs: Vec<_, PORTS> =
                        free[..count].iter_mut().map(AsMut::as_mut).collect();
                    let index = usize::from(object);
                    self.objects[index].process(&mut ProcessContext {
                        frames,
                        inputs: &inputs,
                        outputs: &mut outputs,
                        events: events.get(index).copied().unwrap_or_default(),
                        emit: &mut |event| emit(object, event),
                    });
                    count
                }
                Op::Gain { input, level } => {
                    dsp.gain(ready[usize::from(input)].as_ref(), level, free[0].as_mut());
                    1
                }
                Op::Mix { left, right } => {
                    dsp.mix(
                        ready[usize::from(left)].as_ref(),
                        ready[usize::from(right)].as_ref(),
                        free[0].as_mut(),
                    );
                    1
                }
            };
            used = used.saturating_add(produced);
        }
        Ok(())
    }

    fn check_events(&self, frames: usize, events: &[&[Event<M>]]) -> Result<(), Error> {
        if events.is_empty() {
            return Ok(());
        }
        if events.len() > self.objects.len() {
            return Err(Error::Event);
        }
        let mut addressed = events.iter().filter(|batch| !batch.is_empty()).count();
        for op in self.ops {
            // The decoder allows each object only one call per program.
            if addressed == 0 {
                return Ok(());
            }
            let Op::Call { object, .. } = op else {
                continue;
            };
            let index = usize::from(*object);
            let Some(&batch) = events.get(index).filter(|batch| !batch.is_empty()) else {
                continue;
            };
            let mut previous = 0;
            let ports = self.objects[index].inlets().len();
            for event in batch {
                if event.frame < previous || event.frame >= frames.max(1) || event.port >= ports {
                    return Err(Error::Event);
                }
                previous = event.frame;
            }
            addressed = addressed.saturating_sub(1);
        }
        // A live edit may have disconnected an object that still has queued notes.
        if addressed == 0 {
            Ok(())
        } else {
            Err(Error::Event)
        }
    }
}
