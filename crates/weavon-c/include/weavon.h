/*
 * weavon.h: the C ABI of Weavon (ADR 29).
 *
 * Each call runs in memory in a sandbox. A call does not read or write host
 * files, does not use the network and does not start processes. A call
 * uses the restricted limits of the server. An input larger than 64 MiB
 * gives WEAVON_ERR_INVALID_ARG. An output larger than 64 MiB gives
 * WEAVON_ERR_CONVERT. The nesting depth limit is 512.
 *
 * The work of each call runs on a new thread with a stack of 8 MiB. So a
 * call from a thread with a small stack is safe.
 *
 * Each call that returns a WeavonResult gives the caller ownership of the
 * result. Release each result with weavon_result_free.
 *
 * Weavon catches each internal panic and returns WEAVON_ERR_PANIC. Before
 * that, the default Rust panic hook can write a message to the standard
 * error of the process. Set RUST_BACKTRACE to control the backtrace.
 *
 * Text arguments are NUL-terminated UTF-8 strings. Input buffers are
 * pointer and length pairs. A NULL input with a length of 0 is an empty
 * input.
 */

#ifndef WEAVON_H
#define WEAVON_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes of WeavonResult.status. */

/* The call succeeded. data holds the output. */
#define WEAVON_OK 0
/* An argument is not valid: a NULL pointer with a length, a NULL required
 * string, an input above the size limit, or an unknown mode, diff format
 * or lint format. */
#define WEAVON_ERR_INVALID_ARG 1
/* The conversion failed: for example an unknown reader or writer, a reader
 * error or an output above the size limit. */
#define WEAVON_ERR_CONVERT 2
/* Weavon stopped on an internal error. No unwind crossed the C ABI. */
#define WEAVON_ERR_PANIC 3
/* A string argument or a text input is not valid UTF-8. */
#define WEAVON_ERR_UTF8 4
/* The call was stopped by a WeavonCancelToken. */
#define WEAVON_ERR_CANCELLED 5
/* The call exceeded its timeout_ms deadline. */
#define WEAVON_ERR_TIMEOUT 6

/* Conversion modes. */

/* The Weavon behaviour, with the native extensions and steps. */
#define WEAVON_MODE_NATIVE 0
/* Output compatible with Pandoc 3.14. */
#define WEAVON_MODE_COMPAT_PANDOC_3_14 1
/* Canonical compat constant (alias for WEAVON_MODE_COMPAT_PANDOC_3_14). */
#define WEAVON_COMPAT_PANDOC_3_14 1
/* Backward-compatible aliases kept for callers targeting Pandoc 3.13. */
#define WEAVON_MODE_COMPAT_PANDOC_3_13 1
#define WEAVON_COMPAT_PANDOC_3_13 1

/*
 * The result of a call.
 *
 * status  One of the WEAVON_OK and WEAVON_ERR_ codes.
 * data    On success, a buffer of len output bytes. The byte data[len] is
 *         always 0, so text output is also a C string. Binary output, for
 *         example DOCX, can contain 0 bytes before data[len], so use len.
 *         On failure, data is NULL.
 * len     The number of output bytes, without the trailing 0 byte.
 * error   On failure, a NUL-terminated UTF-8 message. On success, NULL.
 */
typedef struct WeavonResult {
    int32_t status;
    uint8_t *data;
    size_t len;
    char *error;
} WeavonResult;

/*
 * An opaque cooperative cancellation token. Safe to signal from another
 * thread while a conversion is running. Release it with
 * weavon_cancel_token_free after every call that receives it has returned.
 */
typedef struct WeavonCancelToken WeavonCancelToken;

/*
 * Returns the Weavon version, for example "0.3.0". The string is static.
 * Do not free it.
 */
const char *weavon_version(void);

/*
 * Returns the supported input format names for mode, sorted alphabetically,
 * one name per line (each line ends with '\n'). Release the result with
 * weavon_result_free.
 *
 * mode  WEAVON_MODE_NATIVE or WEAVON_COMPAT_PANDOC_3_14.
 */
WeavonResult weavon_list_input_formats(int32_t mode);

/*
 * Returns the supported output format names for mode, sorted alphabetically,
 * one name per line (each line ends with '\n'). Release the result with
 * weavon_result_free.
 *
 * In native mode, the list includes "pdf" (the built-in PDF 1.7 engine) and
 * the native Markdown dialects. In compat mode, "pdf" is omitted because
 * the C ABI sandbox does not run an external PDF engine.
 *
 * mode  WEAVON_MODE_NATIVE or WEAVON_COMPAT_PANDOC_3_14.
 */
WeavonResult weavon_list_output_formats(int32_t mode);

/*
 * Creates a new uncancelled token. Returns NULL only if an internal panic is
 * caught; out-of-memory aborts according to the Rust global allocator.
 * Release the token with weavon_cancel_token_free.
 */
WeavonCancelToken *weavon_cancel_token_new(void);

/*
 * Signals cancellation on token. Once cancelled, the token stays cancelled.
 * Safe to call from any thread and safe to call more than once. A NULL
 * token is a no-op.
 */
void weavon_cancel_token_cancel(WeavonCancelToken *token);

/*
 * Returns 1 if token has been cancelled, or 0 if it is active or NULL.
 * Safe to call from any thread.
 */
int32_t weavon_cancel_token_is_cancelled(const WeavonCancelToken *token);

/*
 * Releases a token returned by weavon_cancel_token_new. A NULL token is a
 * no-op. Do not call while another thread is still using the token or while
 * a call that received the token has not returned.
 */
void weavon_cancel_token_free(WeavonCancelToken *token);

/*
 * Converts input from one format to another. New callers that need standalone
 * templates, HTML math selection, cancellation, or timeouts should prefer
 * weavon_convert_ex.
 *
 * from  The input format with extension changes, for example
 *       "markdown+smart". NULL sniffs the input in native mode and uses
 *       "markdown" in compat mode.
 * to    The output format, for example "html" or "docx". Must not be NULL.
 *       In native mode, "pdf" gives PDF 1.7 from the built-in engine,
 *       with no external program. In compat mode, "pdf" is an unknown
 *       output format (WEAVON_ERR_CONVERT), as in Pandoc 3.14.
 * mode  WEAVON_MODE_NATIVE or WEAVON_COMPAT_PANDOC_3_14.
 */
WeavonResult weavon_convert(const uint8_t *input, size_t input_len, const char *from,
                            const char *to, int32_t mode);

/*
 * Converts input with the native options of the pipeline. The options have
 * an effect only in native mode.
 *
 * main_content  Not 0: HTML input keeps only the main article.
 * clean         Not 0: cleans the document for a language model.
 * base_url      The base URL for relative links and images, or NULL.
 */
WeavonResult weavon_convert_with_options(const uint8_t *input, size_t input_len,
                                         const char *from, const char *to, int32_t mode,
                                         int32_t main_content, int32_t clean,
                                         const char *base_url);

/*
 * Converts input with native pipeline options, an optional cooperative
 * cancellation token, and an optional timeout.
 *
 * Cancellation and timeout are cooperative, not preemptive hard-kills.
 * Weavon checks the token and deadline before parsing, between pipeline
 * stages (include, diagrams, crossref, clean/URL resolution, and write), at
 * cooperative checkpoints inside readers and writers that poll the context
 * (including HTML, DOCX, PPTX, EPUB, and PDF; Markdown also polls timeout_ms
 * during parsing), and before returning. Stages or formats without finer
 * checkpoints run to stage completion before observing cancellation or timeout.
 *
 * If cancel_token is cancelled and timeout_ms has also elapsed,
 * WEAVON_ERR_CANCELLED takes precedence.
 *
 * main_content  Not 0: HTML input keeps only the main article (native mode).
 * clean         Not 0: cleans the document for a language model (native mode).
 * base_url      The base URL for relative links and images, or NULL.
 * timeout_ms    Maximum conversion time in milliseconds, or 0 for no timeout.
 * cancel_token  Optional token from weavon_cancel_token_new, or NULL.
 */
WeavonResult weavon_convert_cancellable(const uint8_t *input, size_t input_len,
                                        const char *from, const char *to, int32_t mode,
                                        int32_t main_content, int32_t clean,
                                        const char *base_url, uint64_t timeout_ms,
                                        const WeavonCancelToken *cancel_token);

/*
 * Extended conversion options for weavon_convert_ex.
 * Initialize with weavon_convert_options_default() so struct_size is set
 * and unused fields default safely to 0 / NULL.
 *
 * Forward and backward compatibility of struct_size:
 * - 0: reads the full current WeavonConvertOptions layout (for callers that
 *   zero-initialize the struct with `{0}`).
 * - A valid field-aligned prefix size (at least covering mode, e.g. from an
 *   older header): reads that prefix and leaves newer fields at defaults.
 * - sizeof(WeavonConvertOptions): reads the full struct.
 * - A larger aligned size from a newer header: accepted when every trailing
 *   extension byte is 0, rejected with WEAVON_ERR_INVALID_ARG otherwise.
 * - Any truncated, mid-field, misaligned, or oversized value is rejected with
 *   WEAVON_ERR_INVALID_ARG before reading past struct_size.
 */
typedef struct WeavonConvertOptions {
    /* Size of this struct in bytes (set to sizeof(WeavonConvertOptions)). */
    size_t struct_size;
    /* WEAVON_MODE_NATIVE (0) or WEAVON_COMPAT_PANDOC_3_14 (1). */
    int32_t mode;
    /* Not 0: HTML input keeps only the main article (native mode). */
    int32_t main_content;
    /* Not 0: cleans the document for a language model (native mode). */
    int32_t clean;
    /* The base URL for relative links and images, or NULL. */
    const char *base_url;
    /* Maximum conversion time in milliseconds, or 0 for no timeout. */
    uint64_t timeout_ms;
    /* Optional token from weavon_cancel_token_new, or NULL. */
    const WeavonCancelToken *cancel_token;
    /* Not 0: emit a standalone document using the format's default template. */
    int32_t standalone;
    /* HTML math method ("mathml", "plain", "svg", "mathjax", "katex"), or NULL. */
    const char *math_method;
    /* Not 0: include a table of contents where the output format supports it. */
    int32_t table_of_contents;
} WeavonConvertOptions;

/*
 * Returns default conversion options with struct_size initialized.
 */
WeavonConvertOptions weavon_convert_options_default(void);

/*
 * Converts input with extended options (standalone, math_method, cancel_token,
 * timeout_ms, and native pipeline options). If options is NULL, defaults are
 * used (native mode, fragment output).
 */
WeavonResult weavon_convert_ex(const uint8_t *input, size_t input_len, const char *from,
                               const char *to, const WeavonConvertOptions *options);

/*
 * Compares two documents block by block and word by word, in native mode.
 *
 * old_from, new_from  The input formats, or NULL to sniff the input.
 * to                  "criticmarkup", "html", "markdown", "docx", "json" or
 *                     "pdf". Must not be NULL. DOCX output has tracked
 *                     changes. PDF output comes from the built-in engine
 *                     and shows the changes in color.
 * author              The author of each change, or NULL.
 */
WeavonResult weavon_diff(const uint8_t *old_input, size_t old_len, const char *old_from,
                         const uint8_t *new_input, size_t new_len, const char *new_from,
                         const char *to, const char *author);

/*
 * Splits a document into chunks for retrieval, in native mode. The output
 * is JSON Lines: one JSON object for each chunk.
 *
 * from            The input format, or NULL to sniff the input.
 * max_tokens      The largest token estimate of a chunk. 0 means 1.
 * overlap_tokens  The tokens that a chunk repeats from the previous chunk.
 * main_content    Not 0: HTML input keeps only the main article.
 * clean           Not 0: cleans the document for a language model.
 */
WeavonResult weavon_chunk(const uint8_t *input, size_t input_len, const char *from,
                          size_t max_tokens, size_t overlap_tokens, int32_t main_content,
                          int32_t clean);

/*
 * Checks a document, in native mode. The checks do not read linked files.
 * A document with findings gives WEAVON_OK: the findings are the output.
 *
 * from    The input format, or NULL to sniff the input.
 * format  "human", "json" or "sarif" (SARIF 2.1.0). Must not be NULL.
 */
WeavonResult weavon_lint(const uint8_t *input, size_t input_len, const char *from,
                         const char *format);

/*
 * Releases the buffers of *result and sets each field of *result to 0 or
 * NULL. A NULL result, a result with NULL data and a NULL error, and a
 * second call on the same result are no-ops. Do not use the old buffers of
 * the result after this call.
 */
void weavon_result_free(WeavonResult *result);

#ifdef __cplusplus
}
#endif

#endif /* WEAVON_H */
