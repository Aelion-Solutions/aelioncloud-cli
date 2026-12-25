use super::{cleanup, jobs};
use crate::cli::{CommandContext, GlobalArgs};
use crate::commands::test_support::{
    cleanup_config, confirmed_test_context, dry_run_test_context, init_test_output, job_fixture,
    live_backend_jwt_token, live_backend_url, save_authenticated_config, success_envelope,
    test_context,
};
use crate::config::AuthKind;
use crate::error::CliError;
use serde_json::json;
use std::path::PathBuf;
use tempfile::tempdir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn table_context(host: String, config_path: PathBuf, yes: bool) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: true,
        no_color: true,
        yes,
        ..Default::default()
    })
}

#[tokio::test]
async fn jobs_fetches_job_list_from_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(
            config_path.as_path(),
            &base_url,
            crate::config::AuthKind::Jwt,
            &jwt,
        );

        let context = test_context(base_url.clone(), config_path.clone());
        jobs(&context).await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/jobs"))
        .and(header("authorization", "Bearer stub-access-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vec![job_fixture("job_1")]))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        crate::config::AuthKind::Jwt,
        "stub-access-token",
    );

    let context = test_context(server.uri(), config_path.clone());
    jobs(&context).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn cleanup_posts_cleanup_request_to_stub_server() {
    init_test_output();

    if let Some(base_url) = live_backend_url() {
        let jwt = live_backend_jwt_token().expect("AELION_CLI_TEST_JWT is required when AELION_CLI_TEST_BACKEND_URL is set for authenticated command tests");
        let temp_dir = tempdir().unwrap();
        let config_path = temp_dir.path().join("config.json");
        save_authenticated_config(
            config_path.as_path(),
            &base_url,
            crate::config::AuthKind::Jwt,
            &jwt,
        );

        let context = confirmed_test_context(base_url.clone(), config_path.clone());
        cleanup(&context, false).await.unwrap();

        cleanup_config(config_path.as_path());
        return;
    }

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/jobs/cleanup"))
        .and(header("authorization", "Bearer stub-access-token"))
        .and(body_json(serde_json::json!({})))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "message": "Cleaned up 2 old jobs",
            "count": 2
        })))
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        crate::config::AuthKind::Jwt,
        "stub-access-token",
    );

    let context = confirmed_test_context(server.uri(), config_path.clone());
    cleanup(&context, false).await.unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn maintenance_table_mode_empty_jobs_dry_run_and_fallback_message_work() {
    init_test_output();
    let server = MockServer::start().await;

    let mut job_without_resource = job_fixture("job_without_resource_12345");
    job_without_resource["resourceType"] = serde_json::Value::Null;
    job_without_resource["resourceId"] = serde_json::Value::Null;

    Mock::given(method("GET"))
        .and(path("/api/jobs"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!([
                job_fixture("job_1234567890"),
                job_without_resource
            ]))),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/jobs/cleanup"))
        .and(body_json(json!({})))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "message": null,
                "count": 5
            }))),
        )
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );

    // Dry run sends zero HTTP requests
    let dry_ctx = dry_run_test_context(server.uri(), config_path.clone());
    cleanup(&dry_ctx, false).await.unwrap();

    // Non-interactive cleanup without --yes or --force fails loudly
    let unconfirmed_ctx = test_context(server.uri(), config_path.clone());
    assert!(matches!(
        cleanup(&unconfirmed_ctx, false).await.unwrap_err(),
        CliError::Config(_)
    ));

    let tbl_ctx = table_context(server.uri(), config_path.clone(), true);
    jobs(&tbl_ctx).await.unwrap();
    cleanup(&tbl_ctx, true).await.unwrap();

    // Cleanup with explicit message in table mode + empty jobs list
    let server2 = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(json!([]))))
        .expect(2)
        .mount(&server2)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/jobs/cleanup"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(success_envelope(json!({
                "message": "Purged 3 completed jobs",
                "count": 3
            }))),
        )
        .expect(1)
        .mount(&server2)
        .await;
    save_authenticated_config(
        config_path.as_path(),
        &server2.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    jobs(&table_context(server2.uri(), config_path.clone(), true))
        .await
        .unwrap();
    jobs(&test_context(server2.uri(), config_path.clone()))
        .await
        .unwrap();
    cleanup(
        &table_context(server2.uri(), config_path.clone(), true),
        true,
    )
    .await
    .unwrap();

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn maintenance_handles_unauthenticated_and_http_errors() {
    init_test_output();
    let server = MockServer::start().await;
    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");

    let unauth_ctx = confirmed_test_context(server.uri(), config_path.clone());
    assert!(matches!(jobs(&unauth_ctx).await, Err(CliError::Auth(_))));
    assert!(matches!(
        cleanup(&unauth_ctx, true).await,
        Err(CliError::Auth(_))
    ));

    Mock::given(method("GET"))
        .and(path("/api/jobs"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "success": false,
            "error": { "code": "FORBIDDEN", "message": "Permission denied for jobs.read" }
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/jobs/cleanup"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "success": false,
            "error": { "code": "INTERNAL", "message": "Worker unavailable" }
        })))
        .mount(&server)
        .await;

    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "maint-secret-token",
    );
    let ctx = confirmed_test_context(server.uri(), config_path.clone());
    let err = jobs(&ctx).await.unwrap_err();
    assert!(err.to_string().contains("jobs.read"));
    assert!(!err.to_string().contains("maint-secret-token"));

    let err = cleanup(&ctx, true).await.unwrap_err();
    assert!(err.to_string().contains("Worker unavailable"));
    assert!(!err.to_string().contains("maint-secret-token"));

    cleanup_config(config_path.as_path());
}

#[tokio::test]
async fn maintenance_jobs_paginated_forwards_query_params() {
    init_test_output();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/jobs"))
        .and(wiremock::matchers::query_param("limit", "25"))
        .and(wiremock::matchers::query_param("offset", "25"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": [job_fixture("job_p1")],
            "pagination": { "total": 60, "limit": 25, "offset": 25, "hasMore": true }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let temp_dir = tempdir().unwrap();
    let config_path = temp_dir.path().join("config.json");
    save_authenticated_config(
        config_path.as_path(),
        &server.uri(),
        AuthKind::Jwt,
        "stub-access-token",
    );
    let ctx = table_context(server.uri(), config_path.clone(), true);
    super::jobs_paginated(
        &ctx,
        &crate::cli::PaginationArgs {
            limit: Some(25),
            offset: Some(25),
        },
    )
    .await
    .unwrap();
    cleanup_config(config_path.as_path());
}
