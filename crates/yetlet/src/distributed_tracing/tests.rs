use super::*;
use opentelemetry::KeyValue;
use opentelemetry::baggage::BaggageExt;
use opentelemetry::trace::TracerProvider;
use opentelemetry_sdk::trace::{Sampler, SdkTracerProvider};
use tracing::subscriber::with_default;
use tracing::{debug_span, info_span};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::Identity;
use tracing_subscriber::prelude::*;

const TRACE: &str = "0000000102030405060708090a0b0c0d";
const PARENT: &str = "00-0000000102030405060708090a0b0c0d-0102030405060708-01";

fn with_bridge(test: impl FnOnce()) {
    let provider = SdkTracerProvider::builder()
        .with_sampler(Sampler::parent_based(Sampler::AlwaysOn))
        .build();
    let layer = tracing_opentelemetry::layer().with_tracer(provider.tracer("test"));
    with_default(tracing_subscriber::registry().with(layer), test);
    provider.shutdown().unwrap();
}

#[test]
fn strict_envelope_rejects_malformed_values() {
    let mut bad = vec![
        vec![],
        PARENT.as_bytes()[..54].to_vec(),
        vec![b'a'; 65_536],
        format!("{PARENT}-").into_bytes(),
        format!(" {PARENT}").into_bytes(),
        format!("{PARENT} ").into_bytes(),
        format!("{PARENT},{PARENT}").into_bytes(),
        PARENT.replace(TRACE, &"0".repeat(32)).into_bytes(),
        PARENT
            .replace("0102030405060708-01", "0000000000000000-01")
            .into_bytes(),
    ];
    for (index, byte) in [
        (1, b'1'),
        (2, b'_'),
        (35, b'0'),
        (52, b' '),
        (3, b'+'),
        (3, b'A'),
        (34, b'g'),
        (36, b'+'),
        (51, b'B'),
        (53, b'+'),
        (53, b'F'),
        (54, b'x'),
        (54, 0xff),
    ] {
        let mut value = PARENT.as_bytes().to_vec();
        value[index] = byte;
        bad.push(value);
    }
    for value in bad {
        let (parent, outcome) = select_parent(InboundPolicy::ContinueTrusted, [value.as_slice()]);
        assert_eq!(outcome, InboundDisposition::Invalid);
        assert!(!parent.has_active_span());
    }
}

#[test]
fn restart_skips_input_and_duplicate_detection_stops_at_two() {
    let mut values = std::iter::repeat_n(PARENT.as_bytes(), 3);
    assert_eq!(
        select_parent(InboundPolicy::default(), &mut values).1,
        InboundDisposition::Ignored
    );
    assert_eq!(values.len(), 3);
    let (parent, outcome) = select_parent(InboundPolicy::ContinueTrusted, &mut values);
    assert_eq!(outcome, InboundDisposition::Invalid);
    assert!(!parent.has_active_span());
    assert_eq!(values.len(), 1);
}

#[test]
fn root_fallback_ignores_both_ambient_contexts() {
    with_bridge(|| {
        let ambient = info_span!(parent: None, "ambient");
        let _entered = ambient.enter();
        let ambient_id = span_ids(&ambient).unwrap().trace_id;
        let remote = SpanContext::new(
            TraceId::from(42),
            SpanId::from(43),
            TraceFlags::SAMPLED,
            true,
            "vendor=private".parse().unwrap(),
        );
        let _attached = Context::new()
            .with_remote_span_context(remote)
            .with_baggage([KeyValue::new("key", "private")])
            .attach();

        for (policy, input, expected) in [
            (
                InboundPolicy::Restart,
                Some(PARENT),
                InboundDisposition::Ignored,
            ),
            (
                InboundPolicy::ContinueTrusted,
                None,
                InboundDisposition::Missing,
            ),
            (
                InboundPolicy::ContinueTrusted,
                Some("bad"),
                InboundDisposition::Invalid,
            ),
            (
                InboundPolicy::ContinueTrusted,
                Some(PARENT),
                InboundDisposition::Continued,
            ),
        ] {
            let root = info_span!(parent: None, "request");
            assert_eq!(
                apply_inbound(&root, policy, input.map(str::as_bytes)),
                Ok(expected)
            );
            let context = root.context();
            assert!(context.baggage().is_empty());
            let active = context.span();
            let local = active.span_context();
            assert!(local.is_valid() && !local.is_remote());
            assert_eq!(local.trace_state(), &TraceState::default());
            assert_ne!(local.trace_id(), ambient_id);
            assert_ne!(local.trace_id(), TraceId::from(42));
            assert_eq!(
                local.trace_id().to_string() == TRACE,
                expected == InboundDisposition::Continued
            );
        }
    });
}

#[test]
fn selected_child_propagates_only_ids_and_sampling_bit() {
    with_bridge(|| {
        for (flags, expected) in [("01", "01"), ("00", "00"), ("ff", "01"), ("fe", "00")] {
            let wire = format!("{}{}", &PARENT[..53], flags);
            let root = info_span!(parent: None, "root");
            assert_eq!(
                apply_inbound(&root, InboundPolicy::ContinueTrusted, [wire.as_bytes()]),
                Ok(InboundDisposition::Continued)
            );
            let root_ids = span_ids(&root).unwrap();
            assert_eq!(root_ids.trace_id.to_string(), TRACE);
            assert_ne!(root_ids.span_id.to_string(), "0102030405060708");
            let child = info_span!(parent: &root, "client");
            let ambient = info_span!(parent: None, "unrelated");
            let _entered = ambient.enter();
            let ids = span_ids(&child).unwrap();
            assert_eq!(ids.trace_id, root_ids.trace_id);
            assert_ne!(ids.span_id, root_ids.span_id);
            assert_eq!(ids.span_id.to_string().len(), 16);
            assert_ne!(ids.span_id, SpanId::INVALID);
            assert_eq!(
                outgoing_traceparent(&child, Destination::default()),
                Ok(None)
            );
            assert_eq!(
                outgoing_traceparent(&child, Destination::Approved),
                Ok(Some(format!("00-{TRACE}-{}-{expected}", ids.span_id)))
            );
            assert_eq!(
                child.context().span().span_context().trace_flags().to_u8(),
                u8::from(expected == "01")
            );
        }
    });
}

fn assert_unavailable(span: &Span) {
    assert_eq!(
        apply_inbound(span, InboundPolicy::ContinueTrusted, [PARENT.as_bytes()]),
        Err(TraceError::Unavailable)
    );
    assert_eq!(span_ids(span), Err(TraceError::Unavailable));
    assert_eq!(
        outgoing_traceparent(span, Destination::Approved),
        Err(TraceError::Unavailable)
    );
    assert_eq!(outgoing_traceparent(span, Destination::Denied), Ok(None));
}

#[test]
fn disabled_missing_and_noop_layers_cannot_supply_local_ids() {
    assert_unavailable(&Span::none());
    with_default(tracing_subscriber::registry(), || {
        assert_unavailable(&info_span!(parent: None, "missing"));
    });
    // A no-op tracer can return a valid but still remote parent context.
    with_default(
        tracing_subscriber::registry().with(tracing_opentelemetry::layer()),
        || {
            assert_unavailable(&info_span!(parent: None, "noop"));
        },
    );
}

#[test]
fn filtered_bridge_cannot_borrow_another_spans_context() {
    let provider = SdkTracerProvider::builder().build();
    let bridge = tracing_opentelemetry::layer()
        .with_tracer(provider.tracer("test"))
        .with_filter(LevelFilter::INFO);
    let subscriber = tracing_subscriber::registry()
        .with(bridge)
        .with(Identity::new().with_filter(LevelFilter::DEBUG));
    with_default(subscriber, || {
        let ambient = info_span!(parent: None, "ambient");
        let _entered = ambient.enter();
        assert!(span_ids(&ambient).is_ok());
        let span = debug_span!(parent: None, "filtered");
        assert!(!span.is_disabled());
        assert_unavailable(&span);
    });
    provider.shutdown().unwrap();
}

#[test]
fn denied_output_does_not_activate_span_and_late_assignment_fails() {
    with_bridge(|| {
        let root = info_span!(parent: None, "root");
        assert_eq!(outgoing_traceparent(&root, Destination::Denied), Ok(None));
        assert_eq!(
            apply_inbound(&root, InboundPolicy::Restart, []),
            Ok(InboundDisposition::Ignored)
        );
        assert_eq!(
            apply_inbound(&root, InboundPolicy::ContinueTrusted, [PARENT.as_bytes()]),
            Err(TraceError::AlreadyStarted)
        );
    });
}
