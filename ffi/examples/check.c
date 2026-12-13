#include "fixreagent.h"
#include <stdio.h>
#include <string.h>

int main(void) {
    const char request[] = "{\"op\":\"plan\",\"version\":\"FIX.4.4\","
        "\"scenario\":\"test_request\",\"options\":{\"local\":\"A\","
        "\"peer\":\"B\",\"utc_ms\":1797156000000}}";
    char *result = fixreagent_run((const uint8_t *)request, strlen(request));
    if (!result) return 1;
    puts(result);
    int ok = strstr(result, "\"action\":\"send\"") != NULL;
    fixreagent_free(result);
    return ok ? 0 : 1;
}
