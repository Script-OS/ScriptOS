use shared::resource_policy::ResourceLimits;

fn limits() -> ResourceLimits {
    ResourceLimits {
        period_ns: 200,
        cpu_time_ns: 100,
        io_bytes: 40,
        virtual_pages: 50,
        preserve_pages: 30,
        resident_pages: 20,
        io_queue_entries: 10,
        processes: 8,
        threads: 7,
        handle_entries: 6,
        inbound_invocations: 5,
    }
}

#[test]
fn period_and_cpu_must_be_nonzero_but_other_zero_ceilings_are_valid() {
    let zero_stocks_and_io = ResourceLimits {
        io_bytes: 0,
        virtual_pages: 0,
        preserve_pages: 0,
        resident_pages: 0,
        io_queue_entries: 0,
        processes: 0,
        threads: 0,
        handle_entries: 0,
        inbound_invocations: 0,
        ..limits()
    };
    assert!(zero_stocks_and_io.is_well_formed());

    let mut invalid = zero_stocks_and_io;
    invalid.period_ns = 0;
    assert!(!invalid.is_well_formed());
    assert!(!zero_stocks_and_io.fits_within(invalid));
    invalid = zero_stocks_and_io;
    invalid.cpu_time_ns = 0;
    assert!(!invalid.is_well_formed());
    assert!(!zero_stocks_and_io.fits_within(invalid));
}

#[test]
fn cpu_time_can_exceed_period_for_multicore_execution() {
    let mut value = limits();
    value.cpu_time_ns = value.period_ns + 1;
    assert!(value.is_well_formed());
}

#[test]
fn memory_ceilings_are_independent() {
    let mut value = limits();
    value.virtual_pages = 0;
    assert!(value.is_well_formed());
    value.preserve_pages = 0;
    assert!(value.is_well_formed());
    value.resident_pages = 0;
    assert!(value.is_well_formed());

    value.virtual_pages = 1;
    value.preserve_pages = 2;
    value.resident_pages = 3;
    assert!(value.is_well_formed());
}

#[test]
fn matching_period_and_each_independent_ceiling_fit() {
    let parent = limits();
    let mut child = parent;
    child.cpu_time_ns = 99;
    child.io_bytes = 39;
    child.virtual_pages = 49;
    child.preserve_pages = 29;
    child.resident_pages = 19;
    child.io_queue_entries = 9;
    child.processes = 7;
    child.threads = 6;
    child.handle_entries = 5;
    child.inbound_invocations = 4;
    assert!(child.fits_within(parent));

    let mut exact = parent;
    assert!(exact.fits_within(parent));
    exact.period_ns = 0;
    assert!(!exact.fits_within(parent));
}

#[test]
fn exceeding_one_dimension_rejects_without_averaging_or_summing() {
    let parent = limits();
    let mutations: [fn(&mut ResourceLimits); 10] = [
        |v| v.cpu_time_ns += 1,
        |v| v.io_bytes += 1,
        |v| v.virtual_pages += 1,
        |v| v.preserve_pages += 1,
        |v| v.resident_pages += 1,
        |v| v.io_queue_entries += 1,
        |v| v.processes += 1,
        |v| v.threads += 1,
        |v| v.handle_entries += 1,
        |v| v.inbound_invocations += 1,
    ];

    for mutate in mutations {
        let mut child = parent;
        mutate(&mut child);
        assert!(!child.fits_within(parent));
    }
}

#[test]
fn periods_must_match_even_when_cpu_average_rate_matches() {
    let parent = limits();
    let mut child = parent;
    child.period_ns = 100;
    child.cpu_time_ns = 50;
    assert!(!child.fits_within(parent));
}

#[test]
fn maximum_values_are_finite_ceilings_without_arithmetic_overflow() {
    let maximum = ResourceLimits {
        period_ns: u64::MAX,
        cpu_time_ns: u64::MAX,
        io_bytes: u64::MAX,
        virtual_pages: u64::MAX,
        preserve_pages: u64::MAX,
        resident_pages: u64::MAX,
        io_queue_entries: u64::MAX,
        processes: u64::MAX,
        threads: u64::MAX,
        handle_entries: u64::MAX,
        inbound_invocations: u64::MAX,
    };
    assert!(maximum.is_well_formed());
    assert!(maximum.fits_within(maximum));

    let mut child = maximum;
    child.cpu_time_ns -= 1;
    child.resident_pages -= 1;
    assert!(child.fits_within(maximum));
}
