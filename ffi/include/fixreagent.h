#ifndef FIXREAGENT_H
#define FIXREAGENT_H
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define FIXREAGENT_ABI 1
uint32_t fixreagent_abi(void);

/* Input buffers must remain readable for the call. Pass the exact byte count.
   Results are owned UTF-8 JSON strings with one key, "ok" or "error".
   Use fixreagent_free once for each non-null result. */
char *fixreagent_run(const uint8_t *json, size_t length);

/* Validate one complete SOH frame. Select FIX 4.2, 4.3 or 4.4 with 42, 43 or 44. */
char *fixreagent_validate(uint32_t version, const uint8_t *wire, size_t length);
void fixreagent_free(char *result);

#ifdef __cplusplus
}
#endif
#endif
