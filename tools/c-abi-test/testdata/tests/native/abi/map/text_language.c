// mln_map_create_options.text_language names the language of the map's text.

#include "support/map.h"
#include "support/test_support.h"

static void a_map_takes_a_language_tag_as_its_text_language(void) {
  mln_runtime runtime = mln_test_create_runtime();
  static const char* const languages[] = {"sr", "zh-Hant-TW"};
  for (size_t index = 0; index < sizeof(languages) / sizeof(languages[0]);
       index += 1) {
    mln_map_create_options options = mln_test_map_options();
    options.text_language = (mln_buffer_view){
      .data = languages[index], .size = strlen(languages[index])
    };
    mln_map map = mln_test_create_map_with_options(runtime, &options);
    mln_test_destroy_map(map);
  }
  mln_test_destroy_runtime(runtime);
}

static void a_map_rejects_a_text_language_that_is_not_a_language_tag(void) {
  mln_runtime runtime = mln_test_create_runtime();
  static const char* const invalid[] = {"en_US.UTF-8", "sr-", "sr Latn"};
  for (size_t index = 0; index < sizeof(invalid) / sizeof(invalid[0]);
       index += 1) {
    mln_map_create_options options = mln_test_map_options();
    options.text_language =
      (mln_buffer_view){.data = invalid[index], .size = strlen(invalid[index])};
    mln_map map = MLN_HANDLE_NULL;
    TEST_ASSERT_EQUAL_INT_MESSAGE(
      MLN_STATUS_INVALID_ARGUMENT,
      mln_test_map_create_status(runtime, &options, &map), invalid[index]
    );
    TEST_ASSERT_EQUAL_UINT64(MLN_HANDLE_NULL, map);
  }
  mln_test_destroy_runtime(runtime);
}

MLN_TEST_GROUP {
  RUN_TEST(a_map_takes_a_language_tag_as_its_text_language);
  RUN_TEST(a_map_rejects_a_text_language_that_is_not_a_language_tag);
}
