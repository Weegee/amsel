/* SPDX-License-Identifier: GPL-3.0-or-later */
/* ML-KEM-768 for browsers which have none of their own: mlkem-native as WebAssembly, see
 * tools/build-mlkem.py. The page writes into these buffers and reads from them. */
#define MLK_CONFIG_FILE "config.h"
#include "mlkem_native.c"
#include "mlkem_native.h"

#define EXPORT(name) __attribute__((export_name(name)))

static uint8_t seed[64], public_key[1184], secret_key[2400], ciphertext[1088], shared[32];

EXPORT("seed") uint8_t *at_seed(void) { return seed; }
EXPORT("public_key") uint8_t *at_public_key(void) { return public_key; }
EXPORT("secret_key") uint8_t *at_secret_key(void) { return secret_key; }
EXPORT("ciphertext") uint8_t *at_ciphertext(void) { return ciphertext; }
EXPORT("shared") uint8_t *at_shared(void) { return shared; }

/* Makes a key pair from the 64 random bytes in `seed` and forgets them. */
EXPORT("generate") int generate(void)
{
  int failed = amsel_keypair_derand(public_key, secret_key, seed);
  mlk_zeroize(seed, sizeof seed);
  return failed;
}

/* Opens `ciphertext` with `secret_key`. */
EXPORT("decapsulate") int decapsulate(void)
{
  return amsel_dec(shared, ciphertext, secret_key);
}

/* Forgets the keys. */
EXPORT("forget") void forget(void)
{
  mlk_zeroize(secret_key, sizeof secret_key);
  mlk_zeroize(shared, sizeof shared);
}
