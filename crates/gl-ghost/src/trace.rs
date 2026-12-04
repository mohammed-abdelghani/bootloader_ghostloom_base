//! I/O Trace & Replay core (docs/01-architecture.md, host-first nucleus).
//! Records every layer operation (op, lba, length, result, payloads) so a
//! problematic session can be replayed deterministically and diffed against
//! the reference model. Wire/export formats land in phase 3.

use crate::error::GhostError;
use crate::layer::{CheckpointId, GhostConfig, GhostLayer};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use gl_hal::BlockRead;

/// Operation kind recorded in a trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceOp {
    Read,
    Write,
    Discard,
    Flush,
    Checkpoint,
    Rollback,
}

/// One recorded operation. Writes carry their payload so replay reproduces
/// the exact logical state; reads record only the range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceRecord {
    pub seq: u64,
    pub op: TraceOp,
    pub lba: u64,
    pub n: u64,
    pub ok: bool,
    /// Short failure code when `ok == false` (see `err_code`).
    pub err: Option<&'static str>,
    /// Write payload (writes only).
    pub data: Option<Vec<u8>>,
    /// Checkpoint name (checkpoints only).
    pub name: Option<String>,
}

/// Short failure code for a trace record (stable across replays).
pub fn err_code(e: &GhostError) -> &'static str {
    match e {
        GhostError::Backing(_) => "backing",
        GhostError::Full => "full",
        GhostError::PolicyUnsupported => "policy",
        GhostError::BadConfig => "config",
        GhostError::BadBuffer => "buffer",
        GhostError::BadLba => "lba",
        GhostError::HeaderCorrupt => "header",
        GhostError::ExportSink => "sink",
        GhostError::UnknownCheckpoint => "checkpoint",
    }
}

/// A captured trace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trace {
    pub records: Vec<TraceRecord>,
}

/// Sink receiving key=value trace lines (docs/01-architecture.md style).
pub trait TraceSink {
    fn record(&mut self, line: &str);
}

/// In-memory sink for tests/host tools.
#[derive(Debug, Default)]
pub struct VecSink {
    pub lines: Vec<String>,
}

impl TraceSink for VecSink {
    fn record(&mut self, line: &str) {
        self.lines.push(String::from(line));
    }
}

/// Wraps a `GhostLayer` and records every operation.
pub struct TracedGhostLayer<B: BlockRead> {
    inner: GhostLayer<B>,
    sink: Option<Box<dyn TraceSink + 'static>>,
    seq: u64,
    pub trace: Trace,
}

impl<B: BlockRead> TracedGhostLayer<B> {
    pub fn new(inner: GhostLayer<B>) -> Self {
        Self {
            inner,
            sink: None,
            seq: 0,
            trace: Trace::default(),
        }
    }

    pub fn with_sink(mut self, sink: Box<dyn TraceSink + 'static>) -> Self {
        self.sink = Some(sink);
        self
    }

    pub fn inner(&self) -> &GhostLayer<B> {
        &self.inner
    }

    pub fn inner_mut(&mut self) -> &mut GhostLayer<B> {
        &mut self.inner
    }

    fn log(
        &mut self,
        op: TraceOp,
        lba: u64,
        n: u64,
        r: &Result<(), GhostError>,
        data: Option<Vec<u8>>,
        name: Option<String>,
    ) {
        let seq = self.seq;
        self.seq += 1;
        let rec = TraceRecord {
            seq,
            op,
            lba,
            n,
            ok: r.is_ok(),
            err: r.as_ref().err().map(err_code),
            data,
            name,
        };
        if let Some(sink) = &mut self.sink {
            let mut line = alloc::format!(
                "seq={} ev={:?} lba={} n={} ok={}",
                rec.seq,
                rec.op,
                rec.lba,
                rec.n,
                rec.ok
            );
            if let Some(e) = rec.err {
                line.push_str(&alloc::format!(" err={e}"));
            }
            sink.record(&line);
        }
        self.trace.records.push(rec);
    }

    pub fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), GhostError> {
        let n = if self.inner.block_size() == 0 {
            0
        } else {
            (buf.len() / self.inner.block_size()) as u64
        };
        let r = self.inner.read(lba, buf);
        self.log(TraceOp::Read, lba, n, &r, None, None);
        r
    }

    pub fn write(&mut self, lba: u64, data: &[u8]) -> Result<(), GhostError> {
        let bs = self.inner.block_size();
        let n = if bs == 0 {
            0
        } else {
            data.len().div_ceil(bs) as u64
        };
        let r = self.inner.write(lba, data);
        self.log(TraceOp::Write, lba, n, &r, Some(Vec::from(data)), None);
        r
    }

    pub fn discard(&mut self, lba: u64, nblk: u64) -> Result<(), GhostError> {
        let r = self.inner.discard(lba, nblk);
        self.log(TraceOp::Discard, lba, nblk, &r, None, None);
        r
    }

    pub fn flush(&mut self) -> Result<(), GhostError> {
        let r = self.inner.flush();
        self.log(TraceOp::Flush, 0, 0, &r, None, None);
        r
    }

    pub fn checkpoint(&mut self, name: &str) -> Result<CheckpointId, GhostError> {
        let r = self.inner.checkpoint(name);
        let logged = r.as_ref().map(|_| ()).map_err(|e| *e);
        self.log(
            TraceOp::Checkpoint,
            0,
            0,
            &logged,
            None,
            Some(String::from(name)),
        );
        r
    }

    pub fn rollback(&mut self, id: CheckpointId) -> Result<(), GhostError> {
        let r = self.inner.rollback(id);
        self.log(TraceOp::Rollback, id.0, 0, &r, None, None);
        r
    }
}

/// Replay a trace against a fresh layer over the same backing. Checkpoint ids
/// reproduce deterministically because ops run in recorded order. Failing
/// ops are re-attempted and must fail the same way (determinism check).
// spec: docs/01-architecture.md (I/O Trace & Replay)
pub fn replay<B: BlockRead>(
    trace: &Trace,
    backing: B,
    region: &mut [u8],
    cfg: GhostConfig,
) -> Result<GhostLayer<B>, GhostError> {
    let mut layer = GhostLayer::new(backing, region, cfg)?;
    let mut checkpoints: Vec<CheckpointId> = Vec::new();
    for rec in &trace.records {
        match rec.op {
            TraceOp::Read => {
                let bs = layer.block_size();
                let mut buf = vec![0u8; (rec.n as usize) * bs];
                let r = layer.read(rec.lba, &mut buf);
                assert_result(rec, &r);
            }
            TraceOp::Write => {
                if let Some(data) = &rec.data {
                    let r = layer.write(rec.lba, data);
                    assert_result(rec, &r);
                }
            }
            TraceOp::Discard => {
                let r = layer.discard(rec.lba, rec.n);
                assert_result(rec, &r);
            }
            TraceOp::Flush => {
                let r = layer.flush();
                assert_result(rec, &r);
            }
            TraceOp::Checkpoint => {
                let name = rec.name.as_deref().unwrap_or("");
                let r = layer.checkpoint(name).map(|id| {
                    checkpoints.push(id);
                });
                assert_result(rec, &r);
            }
            TraceOp::Rollback => {
                let id = CheckpointId(rec.lba);
                let r = layer.rollback(id);
                assert_result(rec, &r);
                let keep = id.0;
                checkpoints.retain(|c| c.0 <= keep);
            }
        }
    }
    Ok(layer)
}

fn assert_result(rec: &TraceRecord, r: &Result<(), GhostError>) {
    match (rec.ok, r) {
        (true, Ok(())) => {}
        (false, Err(e)) => {
            if rec.err != Some(err_code(e)) {
                panic!(
                    "replay mismatch at seq {}: expected err {:?}, got {:?}",
                    rec.seq,
                    rec.err,
                    err_code(e)
                );
            }
        }
        (true, Err(e)) => panic!(
            "replay mismatch at seq {}: op succeeded but originally failed ({:?})",
            rec.seq,
            err_code(e)
        ),
        (false, Ok(())) => panic!(
            "replay mismatch at seq {}: op succeeded where it originally failed",
            rec.seq
        ),
    }
}
