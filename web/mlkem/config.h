/* SPDX-License-Identifier: GPL-3.0-or-later */
/* How mlkem-native is built for the guest page: ML-KEM-768, no assembly, no C library, and only what
 * the guest needs, which is making a key and opening the answer. */
#ifndef LALIA_MLKEM_CONFIG_H
#define LALIA_MLKEM_CONFIG_H
#define MLK_CONFIG_PARAMETER_SET 768
#define MLK_CONFIG_NAMESPACE_PREFIX lalia
#define MLK_CONFIG_NO_ASM
#define MLK_CONFIG_NO_RANDOMIZED_API
#define MLK_CONFIG_NO_ENCAPS_API
#define MLK_CONFIG_INTERNAL_API_QUALIFIER static
#define MLK_CONFIG_EXTERNAL_API_QUALIFIER static
#define MLK_CONFIG_CUSTOM_MEMCPY
#define MLK_CONFIG_CUSTOM_MEMSET
#define MLK_CONFIG_CUSTOM_ZEROIZE
#if !defined(__ASSEMBLER__)
#include <stddef.h>
#include <stdint.h>
static inline void *mlk_memcpy(void *to, const void *from, size_t n)
{
  return __builtin_memcpy(to, from, n);
}
static inline void *mlk_memset(void *at, int value, size_t n)
{
  return __builtin_memset(at, value, n);
}
/* Written through a volatile pointer, so that the compiler cannot leave it out. */
static inline void mlk_zeroize(void *at, size_t n)
{
  volatile unsigned char *p = at;
  while (n--) *p++ = 0;
}
#endif
#endif
