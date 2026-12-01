/* Build configuration for the vendored libspeex (see build.rs), in place of
   the config.h its autotools build would generate. */

#define FLOATING_POINT

/* No alloca or variable-length arrays: each decoder state keeps its own
   scratch stack, which works with every compiler. */

/* The library must never write to the app's stderr. */
#define DISABLE_WARNINGS
#define DISABLE_NOTIFICATIONS

#define EXPORT

#if defined(_MSC_VER) && !defined(__cplusplus)
#define inline __inline
#endif
