// The resource transform, which rewrites a request's URL and adds headers.

#include "support/resources.h"
#include "support/test_support.h"

#if MLN_TEST_PLATFORM_HTTP
#include "support/http_server.h"
#endif

static void keep_request(
  void* user_data, uint32_t kind, mln_buffer_view url,
  mln_resource_transform_request request
) {
  (void)user_data;
  (void)kind;
  (void)url;
  (void)mln_resource_transform_request_complete(request, NULL, NULL);
}

static mln_status submit_resource_transform(
  void* context, const void* descriptor, mln_diagnostic* diagnostic
) {
  mln_test_completion completion = mln_test_completion_default(0);
  const mln_status status = mln_runtime_set_resource_transform(
    *(const mln_runtime*)context, descriptor, &completion.descriptor, diagnostic
  );
  if (status == MLN_STATUS_OK) {
    (void)mln_test_completion_finish(&completion);
  } else {
    mln_test_completion_reject(&completion);
  }
  mln_test_completion_destroy(&completion);
  return status;
}

static void resource_transform_with_zero_size(void* descriptor) {
  ((mln_resource_transform*)descriptor)->size = 0;
}

static void resource_transform_without_callback(void* descriptor) {
  ((mln_resource_transform*)descriptor)->callback = NULL;
}

static const mln_test_validation_case resource_transform_cases[] = {
  {"a well-formed transform", NULL, MLN_STATUS_OK, NULL},
  {"a zero size", resource_transform_with_zero_size,
   MLN_STATUS_INVALID_ARGUMENT, "size"},
  {"no callback", resource_transform_without_callback,
   MLN_STATUS_INVALID_ARGUMENT, "callback"},
};

static void resource_transform_registration_validates_its_descriptor(void) {
  mln_runtime runtime = mln_test_create_runtime();
  const mln_resource_transform transform = {
    .size = sizeof(mln_resource_transform),
    .callback = keep_request,
  };
  mln_test_run_validation_table(
    resource_transform_cases,
    sizeof(resource_transform_cases) / sizeof(resource_transform_cases[0]),
    &transform, sizeof(transform), submit_resource_transform, &runtime
  );
  MLN_TEST_INVALID(mln_test_set_resource_transform(MLN_HANDLE_NULL, NULL));
  MLN_TEST_OK(mln_test_set_resource_transform(runtime, NULL));
  mln_test_destroy_runtime(runtime);
}

#if MLN_TEST_PLATFORM_HTTP

static const char empty_style_json[] =
  "{\"version\":8,\"sources\":{},\"layers\":[]}";

static const char token_header[] = "X-Test-Token";
static const char token_value[] = "secret-token";

// What a transform under test does to each request, and what it saw.
typedef struct transform_probe {
  // Rewrites a path that starts /a/ to /b/.
  bool rewrites_a_to_b;
  // Adds `?attempt=<calls>` to the URL.
  bool numbers_attempts;
  // Adds the token header.
  bool adds_token;
  // The `User-Agent` header to add, or null.
  const char* user_agent;
  // What the calls so far saw. Each call writes `last_url` before it counts
  // itself, so a case reads it after it reads `calls`.
  atomic_int calls;
  atomic_uint last_kind;
  char last_url[512];
  // Whether every call's URL arrived NUL-terminated, as native lends text.
  atomic_bool urls_terminated;
} transform_probe;

static void probe_init(transform_probe* probe) {
  atomic_init(&probe->calls, 0);
  atomic_init(&probe->last_kind, MLN_RESOURCE_KIND_UNKNOWN);
  atomic_init(&probe->urls_terminated, true);
  probe->last_url[0] = '\0';
}

static void transform_request(
  void* user_data, uint32_t kind, mln_buffer_view url_view,
  mln_resource_transform_request request
) {
  transform_probe* probe = user_data;
  const char* url = url_view.data;
  // The library calls a transform from one thread.
  const int call = atomic_load(&probe->calls) + 1;
  (void)snprintf(probe->last_url, sizeof(probe->last_url), "%s", url);
  atomic_store(&probe->last_kind, kind);
  if (!mln_test_lent_text_is_terminated(url_view)) {
    atomic_store(&probe->urls_terminated, false);
  }
  atomic_store(&probe->calls, call);

  char rewritten[512] = "";
  const char* path = probe->rewrites_a_to_b ? strstr(url, "/a/") : NULL;
  if (path != NULL) {
    (void)snprintf(
      rewritten, sizeof(rewritten), "%.*sb/%s", (int)(path - url + 1), url,
      path + 3
    );
  } else if (probe->numbers_attempts) {
    (void)snprintf(rewritten, sizeof(rewritten), "%s?attempt=%d", url, call);
  }
  mln_http_header headers[2];
  size_t header_count = 0;
  if (probe->adds_token) {
    headers[header_count++] = (mln_http_header){
      .name = mln_buffer_view_from_cstr(token_header),
      .value = mln_buffer_view_from_cstr(token_value),
    };
  }
  if (probe->user_agent != NULL) {
    headers[header_count++] = (mln_http_header){
      .name = MLN_BUFFER_LITERAL("User-Agent"),
      .value = mln_buffer_view_from_cstr(probe->user_agent),
    };
  }
  const mln_resource_transform_response response = {
    .size = sizeof(mln_resource_transform_response),
    .url = mln_buffer_view_from_cstr(rewritten),
    .headers = headers,
    .header_count = header_count,
  };
  TEST_ASSERT_EQUAL_INT(
    MLN_STATUS_OK,
    mln_resource_transform_request_complete(request, &response, NULL)
  );
}

static void install_transform(mln_runtime runtime, transform_probe* probe) {
  probe_init(probe);
  const mln_resource_transform transform = {
    .size = sizeof(mln_resource_transform),
    .callback = transform_request,
    .user_data = probe,
  };
  MLN_TEST_OK(mln_test_set_resource_transform(runtime, &transform));
}

static void load_from_server(
  mln_runtime runtime, mln_test_http_server* server, const char* path
) {
  char url[256];
  mln_test_http_server_url(server, path, url, sizeof(url));
  mln_map map = mln_test_create_map(runtime);
  MLN_TEST_OK(mln_test_map_set_style_url(map, url));
  TEST_ASSERT_TRUE_MESSAGE(mln_test_await_style_loaded(runtime, map), path);
  mln_test_destroy_map(map);
}

static bool request_carried_header(
  mln_test_http_server* server, const char* path, const char* name,
  const char* expected
) {
  char value[128];
  return mln_test_http_server_request_header(
           server, path, 0, name, value, sizeof(value)
         ) &&
         strcmp(value, expected) == 0;
}

static bool request_carried_token(
  mln_test_http_server* server, const char* path
) {
  return request_carried_header(server, path, token_header, token_value);
}

static void expect_request_target(
  mln_test_http_server* server, const char* path, int index,
  const char* expected
) {
  char target[512];
  TEST_ASSERT_TRUE_MESSAGE(
    mln_test_http_server_request_target(
      server, path, index, target, sizeof(target)
    ),
    path
  );
  TEST_ASSERT_EQUAL_STRING(expected, target);
}

static void a_resource_transform_changes_requests_until_cleared(void) {
  static const mln_test_http_route routes[] = {
    {.path = "/b/first.json",
     .body = empty_style_json,
     .body_size = sizeof(empty_style_json) - 1},
    {.path = "/a/second.json",
     .body = empty_style_json,
     .body_size = sizeof(empty_style_json) - 1},
  };
  mln_test_http_server* server = mln_test_http_server_start(routes, 2);
  mln_runtime runtime = mln_test_create_runtime();
  transform_probe probe = {.rewrites_a_to_b = true, .adds_token = true};
  install_transform(runtime, &probe);

  load_from_server(runtime, server, "/a/first.json");
  TEST_ASSERT_EQUAL_INT(
    0, mln_test_http_server_requests(server, "/a/first.json")
  );
  TEST_ASSERT_TRUE(request_carried_token(server, "/b/first.json"));
  TEST_ASSERT_EQUAL_UINT32(
    MLN_RESOURCE_KIND_STYLE, atomic_load(&probe.last_kind)
  );
  const int calls = atomic_load(&probe.calls);
  TEST_ASSERT_GREATER_OR_EQUAL_INT(1, calls);

  MLN_TEST_OK(mln_test_set_resource_transform(runtime, NULL));
  load_from_server(runtime, server, "/a/second.json");
  TEST_ASSERT_EQUAL_INT(
    1, mln_test_http_server_requests(server, "/a/second.json")
  );
  TEST_ASSERT_FALSE(request_carried_token(server, "/a/second.json"));
  TEST_ASSERT_EQUAL_INT(calls, atomic_load(&probe.calls));
  mln_test_destroy_runtime(runtime);
  mln_test_http_server_stop(server);
}

// A rate-limited request asks the transform again before its retry, with the
// URL as the style named it, so each attempt carries its own answer.
static void a_retry_asks_the_transform_again(void) {
  static const mln_test_http_route routes[] = {
    {.path = "/limited.json", .status = 429, .headers = "Retry-After: 0\r\n"},
  };
  mln_test_http_server* server = mln_test_http_server_start(routes, 1);
  mln_runtime runtime = mln_test_create_runtime();
  transform_probe probe = {.numbers_attempts = true};
  install_transform(runtime, &probe);
  char url[256];
  mln_test_http_server_url(server, "/limited.json", url, sizeof(url));
  mln_map map = mln_test_create_map(runtime);
  MLN_TEST_OK(mln_test_map_set_style_url(map, url));
  TEST_ASSERT_TRUE(
    mln_test_http_server_wait_for_requests(server, "/limited.json", 2)
  );
  expect_request_target(server, "/limited.json", 0, "/limited.json?attempt=1");
  expect_request_target(server, "/limited.json", 1, "/limited.json?attempt=2");
  mln_test_destroy_map(map);
  mln_test_destroy_runtime(runtime);
  mln_test_http_server_stop(server);
}

// What the provider saw of the style request before it passed it through.
static char provided_url[256];
static atomic_bool provided;

static void record_and_pass_through(
  void* user_data, const mln_resource_request_info* request,
  mln_resource_request handle
) {
  (void)user_data;
  if (!atomic_load(&provided)) {
    const size_t size = request->requested_url.size < sizeof(provided_url)
                          ? request->requested_url.size
                          : sizeof(provided_url) - 1;
    memcpy(provided_url, request->requested_url.data, size);
    provided_url[size] = '\0';
    mln_test_flag_set(&provided);
  }
  mln_test_request_pass_through(handle);
}

// A provider sees the URL before the transform, and the request it passes
// through loads with the transform's changes.
static void a_passed_through_request_reaches_the_transform(void) {
  static const mln_test_http_route routes[] = {
    {.path = "/b/provided.json",
     .body = empty_style_json,
     .body_size = sizeof(empty_style_json) - 1},
  };
  mln_test_http_server* server = mln_test_http_server_start(routes, 1);
  atomic_store(&provided, false);
  mln_runtime runtime = mln_test_create_runtime();
  transform_probe probe = {.rewrites_a_to_b = true, .adds_token = true};
  install_transform(runtime, &probe);
  const mln_resource_provider provider = {
    .size = sizeof(mln_resource_provider),
    .callback = record_and_pass_through,
  };
  MLN_TEST_OK(mln_test_set_resource_provider(runtime, &provider));

  char url[256];
  mln_test_http_server_url(server, "/a/provided.json", url, sizeof(url));
  load_from_server(runtime, server, "/a/provided.json");
  TEST_ASSERT_TRUE(atomic_load(&provided));
  TEST_ASSERT_EQUAL_STRING(url, provided_url);
  TEST_ASSERT_TRUE(request_carried_token(server, "/b/provided.json"));
  mln_test_destroy_runtime(runtime);
  mln_test_http_server_stop(server);
}

static void an_image_source_request_reaches_the_transform_as_an_image(void) {
  static const char overlay_path[] = "/overlay.png";
  mln_test_http_server* server = mln_test_http_server_start(NULL, 0);
  mln_runtime runtime = mln_test_create_runtime();
  transform_probe probe = {0};
  install_transform(runtime, &probe);

  char overlay_url[256];
  mln_test_http_server_url(
    server, overlay_path, overlay_url, sizeof(overlay_url)
  );
  char style[512];
  const int written = snprintf(
    style, sizeof(style),
    "{\"version\":8,\"sources\":{\"overlay\":{\"type\":\"image\",\"url\":"
    "\"%s\",\"coordinates\":[[-1,1],[1,1],[1,-1],[-1,-1]]}},\"layers\":[]}",
    overlay_url
  );
  TEST_ASSERT_TRUE(written > 0 && (size_t)written < sizeof(style));
  mln_map map = mln_test_create_map(runtime);
  MLN_TEST_OK(mln_test_map_set_style_json(
    map, (mln_buffer_view){.data = style, .size = (size_t)written}
  ));
  // The transform kept the request as it was, so it reaches the server.
  TEST_ASSERT_TRUE(
    mln_test_http_server_wait_for_requests(server, overlay_path, 1)
  );
  TEST_ASSERT_GREATER_OR_EQUAL_INT(1, atomic_load(&probe.calls));
  TEST_ASSERT_EQUAL_UINT32(
    MLN_RESOURCE_KIND_IMAGE, atomic_load(&probe.last_kind)
  );
  TEST_ASSERT_EQUAL_STRING(overlay_url, probe.last_url);
  TEST_ASSERT_TRUE(atomic_load(&probe.urls_terminated));
  mln_test_destroy_map(map);
  mln_test_destroy_runtime(runtime);
  mln_test_http_server_stop(server);
}

// A file:// style never reaches the network, so the transform is not called
// for it.
static void a_resource_transform_skips_requests_that_are_not_network(void) {
  char path[1024];
  mln_test_temp_path("resource-transform-style.json", path, sizeof(path));
  FILE* file = fopen(path, "wb");
  TEST_ASSERT_NOT_NULL(file);
  TEST_ASSERT_EQUAL_size_t(
    sizeof(empty_style_json) - 1,
    fwrite(empty_style_json, 1, sizeof(empty_style_json) - 1, file)
  );
  TEST_ASSERT_EQUAL_INT(0, fclose(file));
  char url[1100];
  (void)snprintf(
    url, sizeof(url), "file://%s%s", path[0] == '/' ? "" : "/", path
  );
  for (char* cursor = url; *cursor != '\0'; cursor += 1) {
    if (*cursor == '\\') *cursor = '/';
  }

  mln_runtime runtime = mln_test_create_runtime();
  transform_probe probe = {.adds_token = true};
  install_transform(runtime, &probe);
  mln_map map = mln_test_create_map(runtime);
  MLN_TEST_OK(mln_test_map_set_style_url(map, url));
  TEST_ASSERT_TRUE_MESSAGE(mln_test_await_style_loaded(runtime, map), url);
  TEST_ASSERT_EQUAL_INT(0, atomic_load(&probe.calls));
  mln_test_destroy_map(map);
  mln_test_destroy_runtime(runtime);
  (void)remove(path);
}

static void a_redirect_keeps_headers_only_within_the_origin(void) {
  static const mln_test_http_route other_routes[] = {
    {.path = "/elsewhere.json",
     .body = empty_style_json,
     .body_size = sizeof(empty_style_json) - 1},
  };
  mln_test_http_server* other = mln_test_http_server_start(other_routes, 1);
  static char cross_origin_location[256];
  char elsewhere[200];
  mln_test_http_server_url(
    other, "/elsewhere.json", elsewhere, sizeof(elsewhere)
  );
  (void)snprintf(
    cross_origin_location, sizeof(cross_origin_location), "Location: %s\r\n",
    elsewhere
  );
  const mln_test_http_route routes[] = {
    {.path = "/same-origin.json",
     .status = 302,
     .headers = "Location: /redirected.json\r\n"},
    {.path = "/redirected.json",
     .body = empty_style_json,
     .body_size = sizeof(empty_style_json) - 1},
    {.path = "/cross-origin.json",
     .status = 302,
     .headers = cross_origin_location},
  };
  mln_test_http_server* server = mln_test_http_server_start(routes, 3);
  mln_runtime runtime = mln_test_create_runtime();
  transform_probe probe = {.adds_token = true};
  install_transform(runtime, &probe);

  load_from_server(runtime, server, "/same-origin.json");
  TEST_ASSERT_TRUE(request_carried_token(server, "/same-origin.json"));
  TEST_ASSERT_TRUE(request_carried_token(server, "/redirected.json"));

  load_from_server(runtime, server, "/cross-origin.json");
  TEST_ASSERT_TRUE(request_carried_token(server, "/cross-origin.json"));
  TEST_ASSERT_EQUAL_INT(
    1, mln_test_http_server_requests(other, "/elsewhere.json")
  );
  TEST_ASSERT_FALSE(request_carried_token(other, "/elsewhere.json"));
  mln_test_destroy_runtime(runtime);
  mln_test_http_server_stop(server);
  mln_test_http_server_stop(other);
}

static void a_transforms_user_agent_replaces_the_runtimes(void) {
  static const char runtime_ua[] = "RuntimeApp/1.0";
  static const char override_ua[] = "OverrideApp/2.0";
  static const mln_test_http_route other_routes[] = {
    {.path = "/elsewhere.json",
     .body = empty_style_json,
     .body_size = sizeof(empty_style_json) - 1},
  };
  mln_test_http_server* other = mln_test_http_server_start(other_routes, 1);
  static char cross_origin_location[256];
  char elsewhere[200];
  mln_test_http_server_url(
    other, "/elsewhere.json", elsewhere, sizeof(elsewhere)
  );
  (void)snprintf(
    cross_origin_location, sizeof(cross_origin_location), "Location: %s\r\n",
    elsewhere
  );
  const mln_test_http_route routes[] = {
    {.path = "/default.json",
     .body = empty_style_json,
     .body_size = sizeof(empty_style_json) - 1},
    {.path = "/override.json",
     .status = 302,
     .headers = cross_origin_location},
  };
  mln_test_http_server* server = mln_test_http_server_start(routes, 2);
  mln_runtime runtime =
    mln_test_create_runtime_with_options((mln_runtime_options){
      .size = sizeof(mln_runtime_options),
      .user_agent = MLN_BUFFER_LITERAL("RuntimeApp/1.0"),
    });

  load_from_server(runtime, server, "/default.json");
  TEST_ASSERT_TRUE(
    request_carried_header(server, "/default.json", "User-Agent", runtime_ua)
  );

  transform_probe probe = {.user_agent = override_ua};
  install_transform(runtime, &probe);
  load_from_server(runtime, server, "/override.json");
  TEST_ASSERT_TRUE(
    request_carried_header(server, "/override.json", "User-Agent", override_ua)
  );
  // The redirect to another origin dropped the transform's header.
  TEST_ASSERT_TRUE(
    request_carried_header(other, "/elsewhere.json", "User-Agent", runtime_ua)
  );
  mln_test_destroy_runtime(runtime);
  mln_test_http_server_stop(server);
  mln_test_http_server_stop(other);
}

#endif

MLN_TEST_GROUP {
  RUN_TEST(resource_transform_registration_validates_its_descriptor);
#if MLN_TEST_PLATFORM_HTTP
  RUN_TEST(a_resource_transform_changes_requests_until_cleared);
  RUN_TEST(a_retry_asks_the_transform_again);
  RUN_TEST(a_passed_through_request_reaches_the_transform);
  RUN_TEST(an_image_source_request_reaches_the_transform_as_an_image);
  RUN_TEST(a_resource_transform_skips_requests_that_are_not_network);
  RUN_TEST(a_redirect_keeps_headers_only_within_the_origin);
  RUN_TEST(a_transforms_user_agent_replaces_the_runtimes);
#endif
}
