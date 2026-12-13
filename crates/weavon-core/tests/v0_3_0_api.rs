//! Source written for the weavon-core 0.3.0 API still compiles and works.

use weavon_core::{
    AddressPolicy, ConfiguredNativeHost, Context, ConversionLimits, FetchRequest, Host, Limits,
    NetworkPolicy,
};

#[test]
fn a_limits_literal_with_the_0_3_0_fields_sets_the_limits_of_a_context() {
    let limits = Limits {
        max_nesting_depth: 32,
        max_archive_size: 1 << 20,
        max_archive_entries: 100,
        max_resource_size: 1 << 20,
        max_embedded_size: 1 << 20,
        max_table_cells: 1000,
        max_input_size: 1 << 20,
        max_output_size: 1 << 20,
        max_macro_expansions: 1000,
        max_filter_steps: 1000,
    };
    let mut context = Context::pure();
    context.limits = limits;
    let applied = context.conversion_limits();
    assert_eq!(applied.limits, limits);
    assert_eq!(
        applied.max_xml_memory,
        ConversionLimits::restricted().max_xml_memory
    );
}

#[test]
fn a_fetch_request_literal_with_the_0_3_0_fields_goes_to_a_host() {
    let request = FetchRequest {
        url: "https://example.org/a.png",
        headers: &[],
        max_bytes: 1024,
        timeout: None,
        max_redirects: 0,
        addresses: AddressPolicy::Public,
    };
    let mut host = ConfiguredNativeHost::new(NetworkPolicy::Disabled);
    assert!(host.fetch(&request).is_err());
}

#[test]
fn a_configured_native_host_is_copied() {
    let host = ConfiguredNativeHost::new(NetworkPolicy::Enabled);
    let copy = host;
    assert_eq!(host.network(), copy.network());
    assert_eq!(
        ConfiguredNativeHost::default().network(),
        NetworkPolicy::default()
    );
}
