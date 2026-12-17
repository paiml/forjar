use super::{LambdaAdapterError as E, LambdaRequest as Q, *};
use crate::core::types::neutral_types::FnEndpoint;
use serde_json::json;

fn sample(col: Option<&str>) -> FunctionSpec {
    FunctionSpec {
        fn_name: Some("gh-rx".into()),
        fn_arch: Some("arm64".into()),
        fn_collector: col.map(str::to_owned),
        fn_release_channel: Some("live".into()),
        fn_env: BTreeMap::from([("GH_SECRET".into(), "fleet/s".into())]),
        fn_endpoint: Some(FnEndpoint {
            public: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn code(key: &str) -> LambdaCode {
    LambdaCode {
        s3_bucket: "forjar-artifacts".into(),
        s3_key: key.into(),
    }
}

#[test]
fn live_smoke_flag_is_on_only_for_exact_one() {
    assert!(live_smoke_flag(Some("1")));
    assert!(!live_smoke_flag(Some("0")));
    assert!(!live_smoke_flag(Some("true")));
}

#[test]
fn live_smoke_flag_is_off_when_unset() {
    assert!(!live_smoke_flag(None));
}

#[test]
fn pinned_layers_regions_and_rejections() {
    let x = pinned_otel_collector_layer("us-east-1", "x86_64").expect("x");
    let a = pinned_otel_collector_layer("eu-west-1", "arm64").expect("a");
    assert!(x.layer_arn.ends_with("amd64-ver-0-102-1:1") && x.version == 1);
    assert!(a.layer_arn.ends_with("arm64-ver-0-102-1:1"));
    for bad_reg in ["BAD", "us-gov-west-1", "cn-north-1", "us--1", ""] {
        assert_eq!(
            pinned_otel_collector_layer(bad_reg, "x86_64"),
            Err(E::InvalidRegion(bad_reg.into()))
        );
    }
    assert_eq!(
        pinned_otel_collector_layer("us-east-1", "riscv"),
        Err(E::InvalidArch("riscv".into()))
    );
    let p = "arn:aws:lambda:us-east-1:901920570463:layer:o";
    for sfx in [":latest", ":$LATEST", "", ":0", ":+1"] {
        let bad = format!("{p}{sfx}");
        assert_eq!(validate_pinned_layer_arn(&bad), Err(E::UnpinnedLayer(bad)));
    }
    assert!(live_smoke_flag(Some("1")) && !live_smoke_flag(Some("0")) && !live_smoke_flag(None));
}

#[test]
fn builders_wire_snapshot_and_validation_guards() {
    let role = "arn:aws:iam::123456789012:role/gh-rx";
    let s = sample(Some("sidecar"));
    let cr = build_create_function(&s, "us-east-1", role, code("v1.zip"), &[]).expect("cr");
    let snap = json!({
        "FunctionName": "gh-rx", "Runtime": "provided.al2023", "Handler": "bootstrap", "Role": role,
        "Code": { "S3Bucket": "forjar-artifacts", "S3Key": "v1.zip" },
        "Architectures": ["arm64"], "MemorySize": 256, "Timeout": 5,
        "TracingConfig": { "Mode": "Active" },
        "Layers": ["arn:aws:lambda:us-east-1:901920570463:layer:aws-otel-collector-arm64-ver-0-102-1:1"],
        "Environment": { "Variables": { "GH_SECRET": "fleet/s", "OPENTELEMETRY_COLLECTOR_CONFIG_URI": "/var/task/collector.yaml" } }
    });
    assert_eq!(serde_json::to_value(&cr).expect("j"), snap);
    let mut off = sample(Some("none"));
    off.fn_tracing = Some(false);
    off.fn_endpoint = None;
    let plain = build_create_function(&off, "us-east-1", role, code("v1.zip"), &[]).expect("p");
    assert!(plain.layers.is_empty() && plain.tracing_config.mode == "PassThrough");
    assert_eq!(
        build_put_function_url(&off).expect("u").auth_type,
        "AWS_IAM"
    );
    assert!(build_create_function(
        &sample(Some("bogus")),
        "us-east-1",
        role,
        code("v1.zip"),
        &[]
    )
    .is_err());
    // Cross-region layer & >5 layers rejected
    let wrong_reg = ["arn:aws:lambda:eu-west-1:123456789012:layer:x:1".into()];
    assert!(matches!(
        build_create_function(&s, "us-east-1", role, code("v1.zip"), &wrong_reg),
        Err(E::UnpinnedLayer(_))
    ));
    let six: Vec<String> = (1..=6)
        .map(|i| format!("arn:aws:lambda:us-east-1:123456789012:layer:l{i}:1"))
        .collect();
    assert!(build_create_function(&off, "us-east-1", role, code("v1.zip"), &six[..5]).is_ok());
    assert!(build_create_function(&s, "us-east-1", role, code("v1.zip"), &six[..5]).is_err());
    assert!(build_create_function(&off, "us-east-1", role, code("v1.zip"), &six).is_err());
    let dup = [1, 2].map(|v| format!("arn:aws:lambda:us-east-1:123456789012:layer:x:{v}"));
    assert!(matches!(
        build_create_function(&off, "us-east-1", role, code("v1.zip"), &dup),
        Err(E::InvalidRequest(_))
    ));
    let other_adot = [
        "arn:aws:lambda:us-east-1:901920570463:layer:aws-otel-collector-amd64-ver-0-90-0:1".into(),
    ];
    assert!(matches!(
        build_create_function(&s, "us-east-1", role, code("v1.zip"), &other_adot),
        Err(E::InvalidRequest(_))
    ));
    for bad_v in ["$LATEST", "0", "01", "+1", "abc"] {
        assert!(build_upsert_alias("gh-rx", "live", bad_v).is_err());
    }
    for bad_alias in ["0", "1", "$LATEST", "a b", ""] {
        assert!(build_upsert_alias("gh-rx", bad_alias, "1").is_err());
        let mut ch = sample(None);
        ch.fn_release_channel = Some(bad_alias.into());
        assert!(build_put_function_url(&ch).is_err());
    }
    assert!(build_publish_version("gh-rx", "not-base64").is_err());
}

#[test]
fn fake_adapter_fault_does_not_consume_version_and_display() {
    let role = "arn:aws:iam::123456789012:role/gh-rx";
    let s = sample(Some("sidecar"));
    assert!(SdkLambdaAdapter::new(FakeLambdaApi::default(), "us-gov-west-1").is_err());
    let ad = SdkLambdaAdapter::new(FakeLambdaApi::default(), "us-east-1").expect("ad");
    assert_eq!(ad.region(), "us-east-1");
    let cr = build_create_function(&s, "us-east-1", role, code("v1.zip"), &[]).expect("cr");
    let eu_cr =
        build_create_function(&sample(None), "eu-west-1", role, code("v1.zip"), &[]).expect("eu");
    assert_eq!(
        ad.execute(&Q::CreateFunction(eu_cr)),
        Err(E::InvalidRegion("eu-west-1".into()))
    );
    let mut bad_layer = cr.clone();
    bad_layer
        .layers
        .push("arn:aws:lambda:eu-west-1:123456789012:layer:x:1".into());
    assert!(matches!(
        ad.execute(&Q::CreateFunction(bad_layer)),
        Err(E::UnpinnedLayer(_))
    ));
    let u = build_update_function_code("gh-rx", "arm64", code("v2.zip")).expect("u");
    let sha = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    let p = build_publish_version("gh-rx", sha).expect("p");
    assert!(ad
        .execute(&Q::CreateFunction(cr))
        .expect("c")
        .ends_with(":gh-rx"));
    assert_eq!(
        ad.execute(&Q::UpdateFunctionCode(u)).expect("u"),
        "s3://forjar-artifacts/v2.zip"
    );
    // Fault before publish must NOT consume version 1
    *ad.api().fail_op.borrow_mut() = Some("publish".into());
    assert!(matches!(
        ad.execute(&Q::PublishVersion(p.clone())),
        Err(E::ApiError(_))
    ));
    *ad.api().fail_op.borrow_mut() = None;
    let v = ad.execute(&Q::PublishVersion(p)).expect("p");
    assert_eq!(v, "1");
    let ar = build_upsert_alias("gh-rx", "live", &v).expect("a");
    let ur = build_put_function_url(&s).expect("u");
    assert!(ad
        .execute(&Q::UpsertAlias(ar))
        .expect("al")
        .ends_with(":gh-rx:live"));
    assert!(ad
        .execute(&Q::PutFunctionUrl(ur))
        .expect("url")
        .contains("gh-rx"));
    assert_eq!(ad.api().calls.borrow().len(), 5);
    let errs = [
        E::InvalidArch("a".into()),
        E::InvalidRegion("b".into()),
        E::UnpinnedLayer("c".into()),
        E::InvalidRequest("d".into()),
        E::ApiError("e".into()),
    ];
    assert!(errs.iter().all(|e| !e.to_string().is_empty()));
}

fn assert_strict<T: Serialize + serde::de::DeserializeOwned + PartialEq + fmt::Debug>(
    item: &T,
    ptr: &str,
    extra_key: &str,
) {
    let val = serde_json::to_value(item).expect("serialize");
    assert_eq!(serde_json::from_value::<T>(val.clone()).expect("rt"), *item);
    let mut bad = val;
    let obj = if ptr.is_empty() {
        &mut bad
    } else {
        bad.pointer_mut(ptr).expect("nested object")
    };
    obj[extra_key] = json!(true);
    let err = serde_json::from_value::<T>(bad).unwrap_err();
    assert!(err.to_string().contains(extra_key), "{err}");
}

#[test]
fn lambda_wire_structs_round_trip_and_reject_unknown_fields() {
    let code = LambdaCode {
        s3_bucket: "b".into(),
        s3_key: "k".into(),
    };
    let mut create = build_create_function(
        &sample(Some("sidecar")),
        "us-east-1",
        "arn:aws:iam::000000000000:role/r",
        code.clone(),
        &[],
    )
    .unwrap();
    create.region = String::new(); // `region` is #[serde(skip)]: it does not round-trip
    assert_strict(&create, "", "extra_create");
    for nested in ["/Code", "/TracingConfig", "/Environment"] {
        assert_strict(&create, nested, "extra_nested");
    }
    // the skipped field is rejected as unknown on the struct that declares it
    assert_strict(&create, "", "Region");
    let layer = pinned_otel_collector_layer("us-east-1", "arm64").unwrap();
    assert_strict(&layer, "", "extra_layer");
    let update = build_update_function_code("f", "arm64", code).unwrap();
    assert_strict(&update, "", "extra_update");
    let sha = "A".repeat(43) + "=";
    assert_strict(&build_publish_version("f", &sha).unwrap(), "", "extra_pub");
    assert_strict(
        &build_upsert_alias("f", "live", "1").unwrap(),
        "",
        "extra_alias",
    );
    assert_strict(
        &build_put_function_url(&sample(None)).unwrap(),
        "",
        "extra_url",
    );
}
