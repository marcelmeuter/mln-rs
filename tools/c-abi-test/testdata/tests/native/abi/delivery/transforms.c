// The resource transform for a host that cannot run code on a MapLibre thread:
// a queued transform, which the host answers after dispatch.

#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "support/delivery.h"
#include "support/test_support.h"

#if MLN_TEST_PLATFORM_HTTP
#include "support/http_server.h"
#endif

static const char empty_style_json[] =
  "{\"version\":8,\"sources\":{},\"layers\":[]}";

// What the last dispatched transform call received, copied during the call.
// Dispatch runs on the case's thread.
typedef struct kept_transform {
  size_t calls;
  void* user_data;
  mln_resource_kind kind;
  bool url_terminated;
  char url[256];
  mln_resource_transform_request request;
} kept_transform;

static kept_transform kept;

// Keeps the request for the case to answer after dispatch returns.
static void keep_transform(
  void* user_data, mln_resource_kind kind, mln_buffer_view url,
  mln_resource_transform_request request
) {
  kept.calls += 1;
  kept.user_data = user_data;
  kept.kind = kind;
  kept.url_terminated = mln_test_lent_text_is_terminated(url);
  const size_t size =
    url.size < sizeof(kept.url) ? url.size : sizeof(kept.url) - 1;
  memcpy(kept.url, url.data, size);
  kept.url[size] = '\0';
  kept.request = request;
  mln_test_record_call('t', user_data, MLN_STATUS_OK, 0);
}

static mln_resource_transform queue_transform(
  mln_delivery_queue queue, void* tag
) {
  memset(&kept, 0, sizeof(kept));
  mln_test_calls_reset();
  return (mln_resource_transform){
    .size = sizeof(mln_resource_transform),
    .callback = keep_transform,
    .user_data = tag,
    .queue = queue,
  };
}

// A queue does not stand in for a transform's callback.
static void a_queue_transform_rejects_an_invalid_shape(void) {
  mln_test_delivery_queue queue;
  mln_test_delivery_queue_create(&queue);
  mln_runtime runtime = mln_test_create_runtime();
  mln_resource_transform transform = queue_transform(queue.handle, NULL);
  transform.callback = NULL;
  MLN_TEST_INVALID(mln_test_set_resource_transform(runtime, &transform));
  transform.queue = MLN_HANDLE_NULL;
  MLN_TEST_INVALID(mln_test_set_resource_transform(runtime, &transform));
  mln_test_destroy_runtime(runtime);
  mln_test_delivery_queue_release(&queue);
}

#if MLN_TEST_PLATFORM_HTTP

static mln_buffer_view copy_view(const char* text) {
  const size_t size = strlen(text);
  char* copy = malloc(size);
  TEST_ASSERT_NOT_NULL(copy);
  memcpy(copy, text, size);
  return (mln_buffer_view){.data = copy, .size = size};
}

static mln_resource_transform_request await_transform(
  mln_delivery_queue queue, void* tag
) {
  const size_t before = kept.calls;
  mln_test_dispatch_until_calls(queue, mln_test_calls.count + 1);
  TEST_ASSERT_EQUAL_size_t(before + 1, kept.calls);
  TEST_ASSERT_EQUAL_PTR(tag, kept.user_data);
  return kept.request;
}

static void the_host_answers_a_dispatched_transform_later(void) {
  static const mln_test_http_route routes[] = {
    {.path = "/rewritten.json",
     .body = empty_style_json,
     .body_size = sizeof(empty_style_json) - 1},
  };
  mln_test_http_server* server = mln_test_http_server_start(routes, 1);
  char original[256];
  char rewritten[256];
  mln_test_http_server_url(
    server, "/original.json", original, sizeof(original)
  );
  mln_test_http_server_url(
    server, "/rewritten.json", rewritten, sizeof(rewritten)
  );
  mln_test_delivery_queue queue;
  mln_test_delivery_queue_create(&queue);
  int tag = 0;
  const mln_resource_transform transform = queue_transform(queue.handle, &tag);
  mln_runtime runtime = mln_test_create_runtime();
  MLN_TEST_OK(mln_test_set_resource_transform(runtime, &transform));
  mln_map map = mln_test_create_map(runtime);
  MLN_TEST_OK(mln_test_map_set_style_url(map, original));

  const mln_resource_transform_request request =
    await_transform(queue.handle, &tag);
  TEST_ASSERT_EQUAL_UINT32(MLN_RESOURCE_KIND_STYLE, kept.kind);
  TEST_ASSERT_TRUE(kept.url_terminated);
  TEST_ASSERT_EQUAL_STRING(original, kept.url);

  // The host frees what its answer points to once the call returns.
  mln_http_header* header = malloc(sizeof(*header));
  TEST_ASSERT_NOT_NULL(header);
  *header = (mln_http_header){
    .name = copy_view("X-Token"),
    .value = copy_view("token"),
  };
  const mln_resource_transform_response response = {
    .size = sizeof(mln_resource_transform_response),
    .url = copy_view(rewritten),
    .headers = header,
    .header_count = 1,
  };
  MLN_TEST_OK(mln_resource_transform_request_complete(request, &response, NULL)
  );
  free((char*)header->name.data);
  free((char*)header->value.data);
  free(header);
  free((char*)response.url.data);
  // The answer consumed the handle, so a second answer finds it gone and a
  // release does nothing.
  MLN_TEST_INVALID_STATE(
    mln_test_transform_request_rewrite(request, rewritten)
  );
  mln_handle_dispose(request, NULL);
  TEST_ASSERT_TRUE(mln_test_await_style_loaded(runtime, map));
  TEST_ASSERT_EQUAL_INT(
    1, mln_test_http_server_requests(server, "/rewritten.json")
  );
  TEST_ASSERT_EQUAL_INT(
    0, mln_test_http_server_requests(server, "/original.json")
  );
  char value[64];
  TEST_ASSERT_TRUE(mln_test_http_server_request_header(
    server, "/rewritten.json", 0, "X-Token", value, sizeof(value)
  ));
  TEST_ASSERT_EQUAL_STRING("token", value);

  MLN_TEST_OK(mln_test_set_resource_transform(runtime, NULL));
  mln_test_destroy_map(map);
  mln_test_destroy_runtime(runtime);
  mln_test_delivery_queue_release(&queue);
  mln_test_http_server_stop(server);
}

static void the_host_fails_a_dispatched_transform(void) {
  static const mln_test_http_route routes[] = {
    {.path = "/rewritten.json",
     .body = empty_style_json,
     .body_size = sizeof(empty_style_json) - 1},
  };
  mln_test_http_server* server = mln_test_http_server_start(routes, 1);
  char original[256];
  char rewritten[256];
  mln_test_http_server_url(
    server, "/original.json", original, sizeof(original)
  );
  mln_test_http_server_url(
    server, "/rewritten.json", rewritten, sizeof(rewritten)
  );
  mln_test_delivery_queue queue;
  mln_test_delivery_queue_create(&queue);
  int tag = 0;
  const mln_resource_transform transform = queue_transform(queue.handle, &tag);
  mln_runtime runtime = mln_test_create_runtime();
  MLN_TEST_OK(mln_test_set_resource_transform(runtime, &transform));
  mln_map map = mln_test_create_map(runtime);
  MLN_TEST_OK(mln_test_map_set_style_url(map, original));
  const mln_resource_transform_request request =
    await_transform(queue.handle, &tag);

  // A retry time in the past retries now instead of after the default delay.
  const mln_resource_transform_error error = {
    .size = sizeof(mln_resource_transform_error),
    .fields = MLN_RESOURCE_TRANSFORM_ERROR_RETRY_AFTER,
    .reason = MLN_RESOURCE_ERROR_REASON_RATE_LIMIT,
    .message = mln_buffer_view_from_cstr("no credential yet"),
    .retry_after_unix_ms = (int64_t)time(NULL) * 1000,
  };
  MLN_TEST_OK(mln_resource_transform_request_fail(request, &error, NULL));
  MLN_TEST_INVALID_STATE(
    mln_resource_transform_request_fail(request, &error, NULL)
  );
  char message[512];
  TEST_ASSERT_TRUE(
    mln_test_await_loading_failure(runtime, map, message, sizeof(message))
  );
  TEST_ASSERT_NOT_NULL(strstr(message, "no credential yet"));

  // The retry asks the transform again for the original URL.
  const mln_resource_transform_request retry =
    await_transform(queue.handle, &tag);
  TEST_ASSERT_EQUAL_STRING(original, kept.url);
  MLN_TEST_OK(mln_test_transform_request_rewrite(retry, rewritten));
  TEST_ASSERT_TRUE(mln_test_await_style_loaded(runtime, map));
  TEST_ASSERT_EQUAL_INT(
    1, mln_test_http_server_requests(server, "/rewritten.json")
  );
  TEST_ASSERT_EQUAL_INT(
    0, mln_test_http_server_requests(server, "/original.json")
  );

  MLN_TEST_OK(mln_test_set_resource_transform(runtime, NULL));
  mln_test_destroy_map(map);
  mln_test_destroy_runtime(runtime);
  mln_test_delivery_queue_release(&queue);
  mln_test_http_server_stop(server);
}

// A transform error with only its size set fails the request with
// MLN_RESOURCE_ERROR_REASON_OTHER and the default message.
static void a_zeroed_transform_error_fails_its_request(void) {
  mln_test_http_server* server = mln_test_http_server_start(NULL, 0);
  char original[256];
  mln_test_http_server_url(
    server, "/original.json", original, sizeof(original)
  );
  mln_test_delivery_queue queue;
  mln_test_delivery_queue_create(&queue);
  const mln_resource_transform transform = queue_transform(queue.handle, NULL);
  mln_runtime runtime = mln_test_create_runtime();
  MLN_TEST_OK(mln_test_set_resource_transform(runtime, &transform));
  mln_map map = mln_test_create_map(runtime);
  MLN_TEST_OK(mln_test_map_set_style_url(map, original));
  const mln_resource_transform_request request =
    await_transform(queue.handle, NULL);

  const mln_resource_transform_error error = {
    .size = sizeof(mln_resource_transform_error),
  };
  MLN_TEST_OK(mln_resource_transform_request_fail(request, &error, NULL));
  char message[512];
  TEST_ASSERT_TRUE(
    mln_test_await_loading_failure(runtime, map, message, sizeof(message))
  );
  TEST_ASSERT_NOT_NULL(strstr(message, "resource transform failed"));
  TEST_ASSERT_EQUAL_INT(
    0, mln_test_http_server_requests(server, "/original.json")
  );

  MLN_TEST_OK(mln_test_set_resource_transform(runtime, NULL));
  mln_test_destroy_map(map);
  mln_test_destroy_runtime(runtime);
  mln_test_delivery_queue_release(&queue);
  mln_test_http_server_stop(server);
}

// Each answer that native refuses ends the request as a release does.
static void a_refused_transform_answer_fails_its_request(void) {
  mln_test_http_server* server = mln_test_http_server_start(NULL, 0);
  char original[256];
  mln_test_http_server_url(
    server, "/original.json", original, sizeof(original)
  );
  mln_test_delivery_queue queue;
  mln_test_delivery_queue_create(&queue);
  const mln_resource_transform transform = queue_transform(queue.handle, NULL);
  mln_runtime runtime = mln_test_create_runtime();
  MLN_TEST_OK(mln_test_set_resource_transform(runtime, &transform));
  const mln_resource_transform_error unknown_fields = {
    .size = sizeof(mln_resource_transform_error),
    .fields = 1U << 31U,
    .reason = MLN_RESOURCE_ERROR_REASON_RATE_LIMIT,
  };
  const mln_resource_transform_error unknown_reason = {
    .size = sizeof(mln_resource_transform_error),
    .reason = (mln_resource_error_reason)99,
  };
  // Headers that an answer can't carry: malformed names, values that could
  // split the request or are not UTF-8, and headers that MapLibre or the
  // transport manage themselves.
  static const char invalid_utf8[] = {'b', 'a', 'd', (char)0xFF};
  const mln_http_header refused_headers[] = {
    {.name = MLN_BUFFER_LITERAL("Bad Name"),
     .value = MLN_BUFFER_LITERAL("value")},
    {.name = MLN_BUFFER_LITERAL("Authorization"),
     .value = MLN_BUFFER_LITERAL("secret-token\r\n")},
    {.name = MLN_BUFFER_LITERAL("Range"),
     .value = MLN_BUFFER_LITERAL("bytes=0-1")},
    {.name = MLN_BUFFER_LITERAL("Authorization"),
     .value = {.data = invalid_utf8, .size = sizeof(invalid_utf8)}},
    {.name = {.data = NULL, .size = 1}, .value = MLN_BUFFER_LITERAL("value")},
    {.name = MLN_BUFFER_LITERAL("X-Name"),
     .value = MLN_BUFFER_LITERAL("before\0after")},
  };
  const int refused_header_count =
    (int)(sizeof(refused_headers) / sizeof(refused_headers[0]));
  enum { other_answers = 6 };
  for (int answer = 0; answer < other_answers + refused_header_count;
       ++answer) {
    mln_map map = mln_test_create_map(runtime);
    MLN_TEST_OK(mln_test_map_set_style_url(map, original));
    const mln_resource_transform_request request =
      await_transform(queue.handle, NULL);
    mln_resource_transform_response response = {
      .size = sizeof(mln_resource_transform_response),
    };
    mln_diagnostic diagnostic = {.size = sizeof(diagnostic)};
    switch (answer) {
      case 0:
        response.size = 0;
        MLN_TEST_INVALID(
          mln_resource_transform_request_complete(request, &response, NULL)
        );
        break;
      case 1:
        response.url =
          (mln_buffer_view)MLN_BUFFER_LITERAL("custom://before\0after");
        MLN_TEST_INVALID(
          mln_resource_transform_request_complete(request, &response, NULL)
        );
        break;
      case 2:
        response.header_count = 1;
        MLN_TEST_INVALID(
          mln_resource_transform_request_complete(request, &response, NULL)
        );
        break;
      case 3:
        MLN_TEST_INVALID(
          mln_resource_transform_request_fail(request, NULL, NULL)
        );
        break;
      case 4:
        MLN_TEST_INVALID(
          mln_resource_transform_request_fail(request, &unknown_fields, NULL)
        );
        break;
      case 5:
        MLN_TEST_INVALID(
          mln_resource_transform_request_fail(request, &unknown_reason, NULL)
        );
        break;
      default:
        // The message names the header, never its value.
        response.headers = &refused_headers[answer - other_answers];
        response.header_count = 1;
        MLN_TEST_INVALID(mln_resource_transform_request_complete(
          request, &response, &diagnostic
        ));
        TEST_ASSERT_NOT_NULL(strstr(diagnostic.message, "header 0"));
        TEST_ASSERT_NULL(strstr(diagnostic.message, "secret-token"));
        break;
    }
    // The refused answer ended the handle.
    MLN_TEST_INVALID_STATE(
      mln_resource_transform_request_complete(request, NULL, NULL)
    );
    char message[512];
    TEST_ASSERT_TRUE(
      mln_test_await_loading_failure(runtime, map, message, sizeof(message))
    );
    TEST_ASSERT_NOT_NULL(strstr(message, "without an answer"));
    mln_test_destroy_map(map);
  }
  TEST_ASSERT_EQUAL_INT(
    0, mln_test_http_server_requests(server, "/original.json")
  );

  MLN_TEST_OK(mln_test_set_resource_transform(runtime, NULL));
  mln_test_destroy_runtime(runtime);
  mln_test_delivery_queue_release(&queue);
  mln_test_http_server_stop(server);
}

static void an_unanswered_transform_fails_its_request(void) {
  mln_test_http_server* server = mln_test_http_server_start(NULL, 0);
  char released[256];
  char abandoned[256];
  mln_test_http_server_url(
    server, "/released.json", released, sizeof(released)
  );
  mln_test_http_server_url(
    server, "/abandoned.json", abandoned, sizeof(abandoned)
  );
  mln_test_delivery_queue queue;
  mln_test_delivery_queue_create(&queue);
  const mln_resource_transform transform = queue_transform(queue.handle, NULL);
  mln_runtime runtime = mln_test_create_runtime();
  MLN_TEST_OK(mln_test_set_resource_transform(runtime, &transform));
  char message[512];

  mln_map map = mln_test_create_map(runtime);
  MLN_TEST_OK(mln_test_map_set_style_url(map, released));
  mln_handle_dispose(await_transform(queue.handle, NULL), NULL);
  TEST_ASSERT_TRUE(
    mln_test_await_loading_failure(runtime, map, message, sizeof(message))
  );
  mln_test_destroy_map(map);

  // Releasing the queue releases the request it never dispatched.
  map = mln_test_create_map(runtime);
  const int wakes = atomic_load(&queue.wakes);
  MLN_TEST_OK(mln_test_map_set_style_url(map, abandoned));
  TEST_ASSERT_TRUE(mln_test_wait_for_count(&queue.wakes, wakes + 1));
  mln_test_delivery_queue_release(&queue);
  TEST_ASSERT_TRUE(
    mln_test_await_loading_failure(runtime, map, message, sizeof(message))
  );
  TEST_ASSERT_EQUAL_INT(
    0, mln_test_http_server_requests(server, "/released.json")
  );
  TEST_ASSERT_EQUAL_INT(
    0, mln_test_http_server_requests(server, "/abandoned.json")
  );

  MLN_TEST_OK(mln_test_set_resource_transform(runtime, NULL));
  mln_test_destroy_map(map);
  mln_test_destroy_runtime(runtime);
  mln_test_http_server_stop(server);
}

static void the_release_follows_the_last_transform(void) {
  static const mln_test_http_route routes[] = {
    {.path = "/style.json",
     .body = empty_style_json,
     .body_size = sizeof(empty_style_json) - 1},
  };
  mln_test_http_server* server = mln_test_http_server_start(routes, 1);
  char url[256];
  mln_test_http_server_url(server, "/style.json", url, sizeof(url));
  mln_test_delivery_queue queue;
  mln_test_delivery_queue_create(&queue);
  int tag = 0;
  mln_resource_transform transform = queue_transform(queue.handle, &tag);
  transform.release_user_data = mln_test_record_release;
  mln_runtime runtime = mln_test_create_runtime();
  MLN_TEST_OK(mln_test_set_resource_transform(runtime, &transform));
  mln_map map = mln_test_create_map(runtime);
  MLN_TEST_OK(mln_test_map_set_style_url(map, url));
  const mln_resource_transform_request request =
    await_transform(queue.handle, &tag);

  MLN_TEST_OK(mln_test_set_resource_transform(runtime, NULL));
  mln_test_dispatch_until_calls(queue.handle, 2);
  TEST_ASSERT_EQUAL_CHAR('r', mln_test_call_at(1)->kind);
  TEST_ASSERT_EQUAL_PTR(&tag, mln_test_call_at(1)->user_data);
  // The clear leaves a request already dispatched waiting for its answer, and
  // a null answer sends the request as it is.
  MLN_TEST_OK(mln_resource_transform_request_complete(request, NULL, NULL));
  TEST_ASSERT_TRUE(mln_test_await_style_loaded(runtime, map));
  mln_test_destroy_map(map);
  mln_test_destroy_runtime(runtime);
  mln_test_delivery_queue_release(&queue);
  mln_test_http_server_stop(server);
}

#endif

MLN_TEST_GROUP {
  RUN_TEST(a_queue_transform_rejects_an_invalid_shape);
#if MLN_TEST_PLATFORM_HTTP
  RUN_TEST(the_host_answers_a_dispatched_transform_later);
  RUN_TEST(the_host_fails_a_dispatched_transform);
  RUN_TEST(a_zeroed_transform_error_fails_its_request);
  RUN_TEST(a_refused_transform_answer_fails_its_request);
  RUN_TEST(an_unanswered_transform_fails_its_request);
  RUN_TEST(the_release_follows_the_last_transform);
#endif
}
