use super::*;
use MetricsError::*;
use std::sync::Barrier;
use std::thread;

fn family(name: &str, kind: MetricKind) -> MetricFamily {
    MetricFamily {
        name: name.into(),
        help: "Events".into(),
        unit: "count".into(),
        kind,
        labels: vec![],
    }
}

fn label(name: &str, values: &[&str]) -> LabelDomain {
    LabelDomain {
        name: name.into(),
        values: values.iter().map(|s| s.to_string()).collect(),
    }
}

fn registry(families: Vec<MetricFamily>) -> MetricsRegistry {
    MetricsRegistry::new(MetricsLimits::default(), families).unwrap()
}

fn text(registry: &MetricsRegistry) -> String {
    String::from_utf8(registry.scrape().unwrap()).unwrap()
}

#[test]
fn invalid_or_ambiguous_schema_fails_before_use() {
    let invalid = |families| {
        assert!(matches!(
            MetricsRegistry::new(MetricsLimits::default(), families),
            Err(InvalidSchema)
        ));
    };
    let count = family("n", MetricKind::Counter);
    invalid(vec![]);
    invalid(vec![count.clone(), family("n", MetricKind::Gauge)]);
    for name in ["", "bad-name", "5", "é"] {
        invalid(vec![family(name, MetricKind::Gauge)]);
        invalid(vec![MetricFamily {
            unit: name.into(),
            ..count.clone()
        }]);
    }
    for help in ["", " ", "line\nbreak"] {
        invalid(vec![MetricFamily {
            help: help.into(),
            ..count.clone()
        }]);
    }
    for labels in [
        vec![label("x", &[])],
        vec![label("x", &[""])],
        vec![label("x", &["a", "a"])],
        vec![label("x", &["a"]), label("x", &["b"])],
        vec![label("le", &["a"])],
        vec![label("__id", &["a"])],
        vec![label("bad-key", &["a"])],
    ] {
        invalid(vec![MetricFamily {
            labels,
            ..count.clone()
        }]);
    }
    for bounds in [
        vec![],
        vec![f64::NAN],
        vec![f64::INFINITY],
        vec![-1.],
        vec![1., 1.],
        vec![2., 1.],
    ] {
        invalid(vec![family("h", MetricKind::Histogram(bounds))]);
    }
    for name in ["h_bucket", "h_sum", "h_count"] {
        let h = family("h", MetricKind::Histogram(vec![0.]));
        let n = family(name, MetricKind::Counter);
        invalid(vec![h.clone(), n.clone()]);
        invalid(vec![n, h]);
    }
}

#[test]
fn all_hard_ceilings_are_enforced_even_for_a_small_schema() {
    let d = MetricsLimits::default();
    for limits in [
        MetricsLimits {
            max_families: 65,
            ..d
        },
        MetricsLimits {
            max_series: 8193,
            ..d
        },
        MetricsLimits {
            max_samples: 16385,
            ..d
        },
        MetricsLimits {
            max_buckets: 33,
            ..d
        },
        MetricsLimits { max_labels: 5, ..d },
        MetricsLimits {
            max_string_bytes: 129,
            ..d
        },
        MetricsLimits {
            max_help_bytes: 257,
            ..d
        },
        MetricsLimits {
            max_schema_bytes: 65537,
            ..d
        },
        MetricsLimits {
            max_response_bytes: 2097153,
            ..d
        },
    ] {
        assert!(matches!(
            MetricsRegistry::new(limits, vec![family("n", MetricKind::Counter)]),
            Err(LimitExceeded)
        ));
    }
}

#[test]
fn budgets_charge_all_domains_and_histogram_expansion_before_materialization() {
    let mut h = family("duration", MetricKind::Histogram(vec![1., 2.]));
    h.labels = vec![
        label("kind", &["a", "b"]),
        label("status", &["1", "2", "3"]),
    ];
    let families = vec![h, family("n", MetricKind::Gauge)];
    let exact = MetricsLimits {
        max_families: 2,
        max_series: 7,
        max_samples: 31,
        max_buckets: 2,
        max_labels: 2,
        max_string_bytes: 15,
        max_help_bytes: 6,
        max_schema_bytes: "durationEventscountkindabstatus123nEventscount".len(),
        ..MetricsLimits::default()
    };
    assert!(
        MetricsRegistry::new(exact, families.clone())
            .unwrap()
            .scrape()
            .unwrap()
            .is_empty()
    );
    for limits in [
        MetricsLimits {
            max_families: 1,
            ..exact
        },
        MetricsLimits {
            max_series: 6,
            ..exact
        },
        MetricsLimits {
            max_samples: 30,
            ..exact
        },
        MetricsLimits {
            max_buckets: 1,
            ..exact
        },
        MetricsLimits {
            max_labels: 1,
            ..exact
        },
        MetricsLimits {
            max_string_bytes: 14,
            ..exact
        },
        MetricsLimits {
            max_help_bytes: 5,
            ..exact
        },
        MetricsLimits {
            max_schema_bytes: exact.max_schema_bytes - 1,
            ..exact
        },
    ] {
        assert!(matches!(
            MetricsRegistry::new(limits, families.clone()),
            Err(LimitExceeded)
        ));
    }
    let too_long = "x".repeat(129);
    let n = family("n", MetricKind::Counter);
    for f in [
        family(&too_long, MetricKind::Gauge),
        MetricFamily {
            unit: too_long.clone(),
            ..n.clone()
        },
        MetricFamily {
            help: "h".repeat(257),
            ..n.clone()
        },
        MetricFamily {
            labels: vec![label(&too_long, &["a"])],
            ..n.clone()
        },
        MetricFamily {
            labels: vec![label("x", &[&too_long])],
            ..n
        },
    ] {
        assert!(matches!(
            MetricsRegistry::new(MetricsLimits::default(), vec![f]),
            Err(LimitExceeded)
        ));
    }
}

#[test]
fn distinct_tuples_and_undeclared_private_inputs_never_alias() {
    let mut f = family("n", MetricKind::Counter);
    f.labels = vec![label("x", &["ab", "a"]), label("y", &["bc", "c"])];
    let r = registry(vec![f]);
    assert!(matches!(r.gauge("n"), Err(UnknownFamily)));
    assert!(matches!(r.counter("request_id"), Err(UnknownFamily)));
    let c = r.counter("n").unwrap();
    assert_eq!(c.get(&["ab", "c"]), Ok(None));
    assert_eq!(c.inc(&["a"]), Err(InvalidLabels));
    assert_eq!(c.inc(&["a", "bc", "extra"]), Err(InvalidLabels));
    assert_eq!(c.inc(&["c", "ab"]), Err(InvalidLabels));
    assert_eq!(c.inc(&["ab", &"x".repeat(129)]), Err(InvalidLabels));
    assert_eq!(c.add(&["ab", "c"], u64::MAX), Err(Overflow));
    assert!(text(&r).is_empty());
    c.add(&["ab", "c"], 0).unwrap();
    c.add(&["a", "bc"], 7).unwrap();
    let expected = text(&r);
    assert!(expected.contains("n{x=\"ab\",y=\"c\"} 0\n"));
    assert!(expected.contains("n{x=\"a\",y=\"bc\"} 7\n"));
    for i in 0..10_000 {
        let rejected = format!("/private/url?id={i}:header_body_secret_raw_error");
        let error = c.inc(&["ab", &rejected]).unwrap_err();
        assert_eq!(error, InvalidLabels);
        assert!(!format!("{error:?} {error}").contains("private"));
    }
    assert_eq!(text(&r), expected);
    assert_eq!(r.0.state.lock().unwrap().families[0].series.len(), 2);
}

#[test]
fn failed_scalar_registration_never_publishes_or_updates_a_duplicate() {
    let mut f = family("n", MetricKind::Counter);
    f.labels = vec![label("x", &["a"])];
    let r = registry(vec![f.clone()]);
    let c = r.counter("n").unwrap();
    // Simulate a descriptor collision in the backend before first use.
    Series::new(&f, &["a"])
        .unwrap()
        .register(&r.0.state.lock().unwrap().backend)
        .unwrap();
    let before = text(&r);
    assert_eq!(c.inc(&["a"]), Err(Backend));
    assert_eq!(c.get(&["a"]), Ok(None));
    assert_eq!(text(&r), before);
}

#[test]
fn checked_integers_remain_exact_after_rejection() {
    let r = registry(vec![
        family("n", MetricKind::Counter),
        family("g", MetricKind::Gauge),
    ]);
    let c = r.counter("n").unwrap();
    let g = r.gauge("g").unwrap();
    assert_eq!(c.get(&[]), Ok(Some(0)));
    assert_eq!(g.add(&[], 1), Err(Uninitialized));
    assert_eq!(g.set(&[], i64::MIN), Err(Overflow));
    assert_eq!(g.get(&[]), Ok(None));
    assert!(!text(&r).contains("g "));
    c.add(&[], MAX - 1).unwrap();
    c.inc(&[]).unwrap();
    assert_eq!(c.inc(&[]), Err(Overflow));
    assert_eq!(c.add(&[], u64::MAX), Err(Overflow));
    assert_eq!(c.get(&[]), Ok(Some(MAX)));
    assert!(text(&r).contains("n 9007199254740991\n"));
    for direction in [-1, 1] {
        let edge = direction * MAX as i64;
        g.set(&[], edge - direction).unwrap();
        g.add(&[], direction).unwrap();
        for delta in [direction, if direction < 0 { i64::MIN } else { i64::MAX }] {
            assert_eq!(g.add(&[], delta), Err(Overflow));
        }
        assert_eq!(g.set(&[], edge + direction), Err(Overflow));
        assert_eq!(g.get(&[]), Ok(Some(edge)));
        assert!(text(&r).contains(&format!("g {edge}\n")));
    }
}

#[test]
fn active_guard_decrements_only_after_a_successful_increment() {
    struct Active(Gauge);
    impl Active {
        fn enter(g: &Gauge) -> Result<Self, MetricsError> {
            g.add(&[], 1)?;
            Ok(Self(g.clone()))
        }
    }
    impl Drop for Active {
        fn drop(&mut self) {
            self.0.add(&[], -1).unwrap();
        }
    }
    let g = registry(vec![family("g", MetricKind::Gauge)])
        .gauge("g")
        .unwrap();
    g.set(&[], 0).unwrap();
    let active = Active::enter(&g).unwrap();
    assert_eq!(g.get(&[]), Ok(Some(1)));
    drop(active);
    assert_eq!(g.get(&[]), Ok(Some(0)));
    g.set(&[], MAX as i64).unwrap();
    assert!(matches!(Active::enter(&g), Err(Overflow)));
    assert_eq!(g.get(&[]), Ok(Some(MAX as i64)));
}

#[test]
fn histogram_exact_boundaries_rounding_and_capacity() {
    let r = registry(vec![family("h", MetricKind::Histogram(vec![0., 0.1]))]);
    let h = r.histogram("h").unwrap();
    assert!(text(&r).contains("h_count 0\n"));
    for v in [0., 0.1, 0.2] {
        h.observe(&[], v).unwrap();
    }
    let observed = text(&r);
    for sample in [
        "h_bucket{le=\"0\"} 1",
        "h_bucket{le=\"0.1\"} 2",
        "h_bucket{le=\"+Inf\"} 3",
        "h_count 3",
        "h_sum 0.30000000000000004",
    ] {
        assert!(observed.lines().any(|s| s == sample));
    }
    for v in [-1., f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        assert_eq!(h.observe(&[], v), Err(InvalidSample));
    }
    assert_eq!(text(&r), observed);
    h.observe(&[], f64::MAX).unwrap();
    let at_max = text(&r);
    assert_eq!(h.observe(&[], f64::MAX), Err(Overflow));
    assert_eq!(text(&r), at_max);
    assert_eq!(Histogram::check_capacity(MAX - 1, 0., 1.), Ok(()));
    assert_eq!(Histogram::check_capacity(MAX, 0., 1.), Err(Overflow));
}

#[test]
fn concurrent_recorders_and_snapshots_preserve_one_coherent_series() {
    let mut h = family("h", MetricKind::Histogram(vec![0., 1.]));
    h.labels = vec![label("x", &["a"])];
    let mut n = family("n", MetricKind::Counter);
    n.labels = h.labels.clone();
    let independent = registry(vec![h.clone(), n.clone()]);
    let r = registry(vec![h, n]);
    let hist = r.histogram("h").unwrap();
    let count = r.counter("n").unwrap();
    assert_eq!(hist.observe(&["a"], -1.), Err(InvalidSample));
    assert!(text(&r).is_empty());

    fn snapshot(r: &MetricsRegistry) -> usize {
        let output = text(r);
        let value = |key: &str| {
            let mut found = output.lines().filter_map(|line| line.strip_prefix(key));
            let n = found.next().unwrap().parse::<usize>().unwrap();
            assert!(found.next().is_none());
            n
        };
        let count = value("h_count{x=\"a\"} ");
        assert_eq!(value("h_bucket{x=\"a\",le=\"0\"} "), 0);
        assert_eq!(value("h_bucket{x=\"a\",le=\"1\"} "), count);
        assert_eq!(value("h_bucket{x=\"a\",le=\"+Inf\"} "), count);
        assert_eq!(value("h_sum{x=\"a\"} "), count);
        count
    }

    let start = Barrier::new(5);
    thread::scope(|scope| {
        let (progress, rounds) = std::sync::mpsc::sync_channel(0);
        for worker in 0..4 {
            let (start, hist, count, progress) = (&start, &hist, &count, progress.clone());
            scope.spawn(move || {
                start.wait();
                for i in 0..1000 {
                    hist.observe(&["a"], 1.).unwrap();
                    count.inc(&["a"]).unwrap();
                    if worker == 0 && i % 10 == 0 {
                        progress.send(()).unwrap();
                    }
                }
            });
        }
        drop(progress);
        start.wait();
        let mut previous = 0;
        for _ in 0..100 {
            rounds.recv().unwrap();
            let current = snapshot(&r);
            assert!(current >= previous);
            previous = current;
        }
    });
    assert_eq!(snapshot(&r), 4000);
    assert_eq!(count.get(&["a"]), Ok(Some(4000)));
    assert!(text(&independent).is_empty());
}

#[test]
fn one_scrape_through_encoding_and_recording_continues() {
    struct DuringEncoding<'a> {
        registry: &'a MetricsRegistry,
        bytes: Vec<u8>,
    }
    impl Write for DuringEncoding<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.bytes.is_empty() {
                assert!(self.registry.0.state.try_lock().is_ok());
                thread::scope(|scope| {
                    scope.spawn(|| {
                        assert_eq!(self.registry.scrape(), Err(Busy));
                        self.registry.counter("n").unwrap().inc(&[]).unwrap();
                    });
                });
            }
            self.bytes.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let r = registry(vec![family("n", MetricKind::Counter)]);
    let mut output = DuringEncoding {
        registry: &r,
        bytes: vec![],
    };
    r.encode(&mut output).unwrap();
    assert!(String::from_utf8(output.bytes).unwrap().contains("n 0\n"));
    assert!(text(&r).contains("n 1\n"));
}

#[test]
fn response_budget_never_returns_a_prefix_or_leaks_admission() {
    let f = family("n", MetricKind::Counter);
    let expected = registry(vec![f.clone()]).scrape().unwrap();
    let exact = MetricsLimits {
        max_response_bytes: expected.len(),
        ..MetricsLimits::default()
    };
    assert_eq!(
        MetricsRegistry::new(exact, vec![f.clone()])
            .unwrap()
            .scrape(),
        Ok(expected)
    );
    let short = MetricsLimits {
        max_response_bytes: exact.max_response_bytes - 1,
        ..exact
    };
    let r = MetricsRegistry::new(short, vec![f]).unwrap();
    assert_eq!(r.scrape(), Err(ResponseTooLarge));
    assert_eq!(r.scrape(), Err(ResponseTooLarge));
    assert_eq!(r.counter("n").unwrap().get(&[]), Ok(Some(0)));
}

#[test]
fn poisoned_owner_reports_failure() {
    let r = registry(vec![family("n", MetricKind::Counter)]);
    let c = r.counter("n").unwrap();
    let owner = r.clone();
    assert!(
        thread::spawn(move || {
            let _guard = owner.0.state.lock().unwrap();
            panic!("simulated owner failure");
        })
        .join()
        .is_err()
    );
    assert_eq!(c.inc(&[]), Err(Poisoned));
    assert_eq!(r.scrape(), Err(Poisoned));
}
