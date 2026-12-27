/* One still picture through SVT-AV1-HDR. lib.rs gives planes of 16-bit samples (8- or 10-bit values) and the
 * settings by the names the command line has, and gets the AV1 OBU stream back. One call at a time (lib.rs sees
 * to that): the library's log, and so the error text, is global. */
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "EbSvtAv1Enc.h"

static char last_error[400];

static void on_log(void *context, SvtAv1LogLevel level, const char *tag, const char *fmt, va_list args) {
  (void)context;
  (void)tag;
  /* the first error says what is wrong, those after it follow from it */
  if ((level == SVT_AV1_LOG_ERROR || level == SVT_AV1_LOG_FATAL) && !last_error[0]) {
    vsnprintf(last_error, sizeof last_error, fmt, args);
    last_error[strcspn(last_error, "\r\n")] = 0;
  }
}

static void fail(char *err, size_t n, const char *what) {
  snprintf(err, n, "SVT-AV1-HDR: %s%s%s", what, last_error[0] ? ": " : "", last_error);
}

/* options: name, value, name, value, ..., NULL. planes: Y, Cb, Cr, tightly packed. 0 on success, with *out (free
 * with svt_shim_free) and *out_len set; else 1 and a message in err. */
int svt_shim_encode(unsigned width, unsigned height, unsigned depth, int yuv444, const char *const *options,
                    const unsigned short *const planes[3], unsigned char **out, size_t *out_len, char *err, size_t err_len) {
  EbComponentType *handle = NULL;
  EbSvtAv1EncConfiguration cfg;
  EbSvtIOFormat io;
  EbBufferHeaderType in, eos;
  unsigned char *packed = NULL, *data = NULL;
  size_t len = 0, bytes = depth > 8 ? 2 : 1;
  int ok = 0, started = 0, last = 0;
  const size_t cw = yuv444 ? width : (width + 1) / 2, ch = yuv444 ? height : (height + 1) / 2;
  const size_t luma = (size_t)width * height, chroma = cw * ch, total = (luma + 2 * chroma) * bytes;

  last_error[0] = 0;
  if (total > 0xFFFFFFFFu) {
    fail(err, err_len, "the image is too large");
    return 1;
  }
  svt_av1_set_log_callback(on_log, NULL);
  memset(&cfg, 0, sizeof cfg);
  if (svt_av1_enc_init_handle(&handle, &cfg) != EB_ErrorNone) {
    fail(err, err_len, "could not start");
    return 1;
  }
  cfg.source_width = width;
  cfg.source_height = height;
  cfg.frame_rate_numerator = 1;
  cfg.frame_rate_denominator = 1;
  cfg.encoder_bit_depth = depth;
  cfg.encoder_color_format = yuv444 ? EB_YUV444 : EB_YUV420;
  for (; options[0]; options += 2) {
    if (svt_av1_enc_parse_parameter(&cfg, options[0], options[1]) != EB_ErrorNone) {
      char what[120];
      snprintf(what, sizeof what, "does not take %s %s", options[0], options[1]);
      fail(err, err_len, what);
      goto done;
    }
  }
  if (svt_av1_enc_set_parameter(handle, &cfg) != EB_ErrorNone) {
    fail(err, err_len, "does not take these settings");
    goto done;
  }
  if (svt_av1_enc_init(handle) != EB_ErrorNone) {
    fail(err, err_len, "could not start");
    goto done;
  }
  started = 1;

  memset(&io, 0, sizeof io);
  if (bytes == 2) {
    io.luma = (uint8_t *)planes[0];
    io.cb = (uint8_t *)planes[1];
    io.cr = (uint8_t *)planes[2];
  } else {
    size_t i;
    packed = (unsigned char *)malloc(total);
    if (!packed) {
      fail(err, err_len, "out of memory");
      goto done;
    }
    for (i = 0; i < luma; i++) packed[i] = (unsigned char)planes[0][i];
    for (i = 0; i < chroma; i++) {
      packed[luma + i] = (unsigned char)planes[1][i];
      packed[luma + chroma + i] = (unsigned char)planes[2][i];
    }
    io.luma = packed;
    io.cb = packed + luma;
    io.cr = packed + luma + chroma;
  }
  io.y_stride = width; /* in samples */
  io.cb_stride = io.cr_stride = (uint32_t)cw;
  memset(&in, 0, sizeof in);
  in.size = sizeof in;
  in.p_buffer = (uint8_t *)&io;
  in.n_filled_len = in.n_alloc_len = (uint32_t)total;
  in.pic_type = EB_AV1_KEY_PICTURE;
  memset(&eos, 0, sizeof eos);
  eos.size = sizeof eos;
  eos.flags = EB_BUFFERFLAG_EOS;
  eos.pic_type = EB_AV1_INVALID_PICTURE;
  if (svt_av1_enc_send_picture(handle, &in) != EB_ErrorNone || svt_av1_enc_send_picture(handle, &eos) != EB_ErrorNone) {
    fail(err, err_len, "could not encode");
    goto done;
  }
  while (!last) {
    EbBufferHeaderType *packet = NULL;
    EbErrorType r = svt_av1_enc_get_packet(handle, &packet, 1);
    if (r == EB_NoErrorEmptyQueue) break;
    if (r != EB_ErrorNone || !packet) {
      if (packet) svt_av1_enc_release_out_buffer(&packet);
      fail(err, err_len, "could not encode");
      goto done;
    }
    last = (packet->flags & EB_BUFFERFLAG_EOS) != 0;
    if (packet->n_filled_len) {
      unsigned char *more = (unsigned char *)realloc(data, len + packet->n_filled_len);
      if (!more) {
        svt_av1_enc_release_out_buffer(&packet);
        fail(err, err_len, "out of memory");
        goto done;
      }
      data = more;
      memcpy(data + len, packet->p_buffer, packet->n_filled_len);
      len += packet->n_filled_len;
    }
    svt_av1_enc_release_out_buffer(&packet);
  }
  if (!len) {
    fail(err, err_len, "no output");
    goto done;
  }
  ok = 1;
done:
  if (started) svt_av1_enc_deinit(handle);
  svt_av1_enc_deinit_handle(handle);
  free(packed);
  if (!ok) {
    free(data);
    return 1;
  }
  *out = data;
  *out_len = len;
  return 0;
}

void svt_shim_free(unsigned char *p) { free(p); }

const char *svt_shim_version(void) { return svt_av1_get_version(); }
