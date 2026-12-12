#![allow(clippy::unwrap_used)]
use heap_model::compact::{
    EdgeFact, EdgeStrength, ImportEdgeFact, ImportObjectFact, ObjectFact, ObjectKind, ReferenceSite,
};

#[test]
fn import_objects_preserve_presence_extremes_and_public_serialization() {
    for class_address in [None, Some(0), Some(1), Some(u64::MAX)] {
        for array_len in [None, Some(0), Some(1), Some(u64::MAX)] {
            for kind in [
                ObjectKind::Class,
                ObjectKind::Instance,
                ObjectKind::ObjectArray,
                ObjectKind::PrimitiveArray,
            ] {
                for primitive_type in [None, Some(0), Some(u8::MAX)] {
                    let fact = ObjectFact {
                        address: u64::MAX,
                        class_address,
                        record_offset: u64::MAX - 1,
                        payload_offset: u64::MAX - 2,
                        payload_len: u64::MAX - 3,
                        array_len,
                        kind,
                        primitive_type,
                        shallow_size: u64::MAX - 4,
                    };
                    let mut compact = ImportObjectFact::from(fact.clone());
                    assert_eq!(compact.to_fact(), fact);
                    let public = serde_json::to_value(&fact).unwrap();
                    assert_eq!(serde_json::to_value(compact).unwrap(), public);
                    assert_eq!(
                        serde_json::from_value::<ImportObjectFact>(public).unwrap(),
                        compact
                    );
                    for value in [Some(0), None, Some(u64::MAX), Some(42)] {
                        compact.set_class_address(value);
                        assert_eq!(compact.class_address(), value);
                        assert_eq!(compact.array_len(), array_len);
                    }
                }
            }
        }
    }
}

#[test]
fn import_edges_preserve_full_addresses_sites_strengths_and_public_serialization() {
    let sites = [
        ReferenceSite::InstanceField(u32::MAX),
        ReferenceSite::StaticField(u32::MAX),
        ReferenceSite::ArrayElement(0),
        ReferenceSite::ArrayElement(u64::from(u32::MAX) - 1),
        ReferenceSite::ArrayElement(u64::from(u32::MAX)),
        ReferenceSite::Class,
        ReferenceSite::Superclass,
        ReferenceSite::ClassLoader,
        ReferenceSite::Signers,
        ReferenceSite::ProtectionDomain,
        ReferenceSite::ConstantPool(u32::MAX),
        ReferenceSite::Reserved(u8::MAX),
    ];
    for site in sites {
        for strength in [EdgeStrength::Strong, EdgeStrength::Weak] {
            for (source, target) in [(0, u64::MAX), (u64::MAX, 0), (u64::MAX - 1, 1)] {
                let fact = EdgeFact {
                    source,
                    target,
                    site,
                    strength,
                };
                let compact = ImportEdgeFact::try_from(fact).unwrap();
                assert_eq!(compact.to_fact(), fact);
                let public = serde_json::to_value(fact).unwrap();
                assert_eq!(serde_json::to_value(compact).unwrap(), public);
                assert_eq!(
                    serde_json::from_value::<ImportEdgeFact>(public).unwrap(),
                    compact
                );
            }
        }
    }
}

#[test]
fn oversized_import_array_ordinals_are_typed_errors_never_truncated() {
    for array_ordinal in [u64::from(u32::MAX) + 1, u64::MAX] {
        let fact = EdgeFact {
            source: u64::MAX,
            target: u64::MAX - 1,
            site: ReferenceSite::ArrayElement(array_ordinal),
            strength: EdgeStrength::Weak,
        };
        let error = ImportEdgeFact::try_from(fact).unwrap_err();
        assert_eq!(error.array_ordinal, array_ordinal);
        assert!(error.to_string().contains("exceeds u32"));
        assert!(
            serde_json::from_value::<ImportEdgeFact>(serde_json::to_value(fact).unwrap()).is_err()
        );
    }
}

#[test]
fn import_arrays_use_at_most_sixty_four_and_twenty_four_bytes_per_fact() {
    assert!(std::mem::size_of::<ImportObjectFact>() <= 64);
    assert!(std::mem::size_of::<ImportEdgeFact>() <= 24);
}
