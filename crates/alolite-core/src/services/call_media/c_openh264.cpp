#include <cstdint>
#include <cstring>

#ifdef HAS_OPENH264
#include <wels/codec_api.h>
#include <wels/codec_app_def.h>
#include <wels/codec_def.h>
#endif

extern "C" {

int alolite_openh264_available() {
#ifdef HAS_OPENH264
    return 1;
#else
    return 0;
#endif
}

struct AloliteH264Encoder {
#ifdef HAS_OPENH264
    ISVCEncoder* enc;
    int width;
    int height;
    int force_idr;
#else
    int unused;
#endif
};

struct AloliteH264Decoder {
#ifdef HAS_OPENH264
    ISVCDecoder* dec;
#else
    int unused;
#endif
};

AloliteH264Encoder* alolite_h264_encoder_create(int width, int height, int bitrate_bps, int fps) {
#ifdef HAS_OPENH264
    ISVCEncoder* enc = nullptr;
    if (WelsCreateSVCEncoder(&enc) != 0 || enc == nullptr) {
        return nullptr;
    }
    SEncParamBase param;
    std::memset(&param, 0, sizeof(param));
    param.iUsageType = CAMERA_VIDEO_REAL_TIME;
    param.fMaxFrameRate = static_cast<float>(fps > 0 ? fps : 24);
    param.iPicWidth = width;
    param.iPicHeight = height;
    param.iTargetBitrate = bitrate_bps > 0 ? bitrate_bps : 500000;
    if (enc->Initialize(&param) != cmResultSuccess) {
        WelsDestroySVCEncoder(enc);
        return nullptr;
    }
    auto* wrap = new AloliteH264Encoder();
    wrap->enc = enc;
    wrap->width = width;
    wrap->height = height;
    wrap->force_idr = 1;
    return wrap;
#else
    (void)width;
    (void)height;
    (void)bitrate_bps;
    (void)fps;
    return nullptr;
#endif
}

void alolite_h264_encoder_destroy(AloliteH264Encoder* wrap) {
#ifdef HAS_OPENH264
    if (wrap != nullptr) {
        if (wrap->enc != nullptr) {
            wrap->enc->Uninitialize();
            WelsDestroySVCEncoder(wrap->enc);
        }
        delete wrap;
    }
#else
    (void)wrap;
#endif
}

void alolite_h264_encoder_force_keyframe(AloliteH264Encoder* wrap) {
#ifdef HAS_OPENH264
    if (wrap != nullptr) {
        wrap->force_idr = 1;
    }
#else
    (void)wrap;
#endif
}

int alolite_h264_encoder_encode(
    AloliteH264Encoder* wrap,
    const uint8_t* i420_data,
    int i420_len,
    uint8_t* out_buf,
    int out_cap,
    int* out_is_keyframe
) {
#ifdef HAS_OPENH264
    if (wrap == nullptr || wrap->enc == nullptr || i420_data == nullptr || out_buf == nullptr) {
        return -1;
    }
    const int y_plane = wrap->width * wrap->height;
    const int uv_plane = y_plane / 4;
    if (i420_len < y_plane + 2 * uv_plane) {
        return -1;
    }
    if (wrap->force_idr != 0) {
        wrap->enc->ForceIntraFrame(true);
        wrap->force_idr = 0;
    }

    SSourcePicture pic;
    std::memset(&pic, 0, sizeof(pic));
    pic.iPicWidth = wrap->width;
    pic.iPicHeight = wrap->height;
    pic.iColorFormat = videoFormatI420;
    pic.iStride[0] = wrap->width;
    pic.iStride[1] = wrap->width / 2;
    pic.iStride[2] = wrap->width / 2;
    pic.pData[0] = const_cast<uint8_t*>(i420_data);
    pic.pData[1] = const_cast<uint8_t*>(i420_data + y_plane);
    pic.pData[2] = const_cast<uint8_t*>(i420_data + y_plane + uv_plane);

    SFrameBSInfo info;
    std::memset(&info, 0, sizeof(info));
    if (wrap->enc->EncodeFrame(&pic, &info) != cmResultSuccess) {
        return -1;
    }
    if (info.eFrameType == videoFrameTypeSkip || info.eFrameType == videoFrameTypeInvalid) {
        if (out_is_keyframe != nullptr) {
            *out_is_keyframe = 0;
        }
        return 0;
    }

    int written = 0;
    for (int i = 0; i < info.iLayerNum; ++i) {
        const SLayerBSInfo& layer = info.sLayerInfo[i];
        int layer_bytes = 0;
        for (int n = 0; n < layer.iNalCount; ++n) {
            layer_bytes += layer.pNalLengthInByte[n];
        }
        if (written + layer_bytes > out_cap) {
            return -1;
        }
        std::memcpy(out_buf + written, layer.pBsBuf, static_cast<size_t>(layer_bytes));
        written += layer_bytes;
    }
    if (out_is_keyframe != nullptr) {
        *out_is_keyframe = (info.eFrameType == videoFrameTypeIDR) ? 1 : 0;
    }
    return written;
#else
    (void)wrap;
    (void)i420_data;
    (void)i420_len;
    (void)out_buf;
    (void)out_cap;
    (void)out_is_keyframe;
    return -1;
#endif
}

AloliteH264Decoder* alolite_h264_decoder_create() {
#ifdef HAS_OPENH264
    ISVCDecoder* dec = nullptr;
    if (WelsCreateDecoder(&dec) != 0 || dec == nullptr) {
        return nullptr;
    }
    SDecodingParam param;
    std::memset(&param, 0, sizeof(param));
    param.sVideoProperty.eVideoBsType = VIDEO_BITSTREAM_AVC;
    if (dec->Initialize(&param) != cmResultSuccess) {
        WelsDestroyDecoder(dec);
        return nullptr;
    }
    auto* wrap = new AloliteH264Decoder();
    wrap->dec = dec;
    return wrap;
#else
    return nullptr;
#endif
}

void alolite_h264_decoder_destroy(AloliteH264Decoder* wrap) {
#ifdef HAS_OPENH264
    if (wrap != nullptr) {
        if (wrap->dec != nullptr) {
            wrap->dec->Uninitialize();
            WelsDestroyDecoder(wrap->dec);
        }
        delete wrap;
    }
#else
    (void)wrap;
#endif
}

int alolite_h264_decoder_decode(
    AloliteH264Decoder* wrap,
    const uint8_t* annex_b,
    int annex_b_len,
    uint8_t* out_i420,
    int out_cap,
    int* out_width,
    int* out_height
) {
#ifdef HAS_OPENH264
    if (wrap == nullptr || wrap->dec == nullptr || annex_b == nullptr || out_i420 == nullptr) {
        return -1;
    }
    uint8_t* dst[3] = { nullptr, nullptr, nullptr };
    SBufferInfo buf_info;
    std::memset(&buf_info, 0, sizeof(buf_info));
    const DECODING_STATE st = wrap->dec->DecodeFrameNoDelay(annex_b, annex_b_len, dst, &buf_info);
    if (st != dsErrorFree || buf_info.iBufferStatus != 1) {
        return 0;
    }
    const int w = buf_info.UsrData.sSystemBuffer.iWidth;
    const int h = buf_info.UsrData.sSystemBuffer.iHeight;
    const int stride_y = buf_info.UsrData.sSystemBuffer.iStride[0];
    const int stride_uv = buf_info.UsrData.sSystemBuffer.iStride[1];
    const int needed = (w * h) + 2 * ((w / 2) * (h / 2));
    if (w <= 0 || h <= 0 || needed > out_cap) {
        return -1;
    }
    int off = 0;
    for (int row = 0; row < h; ++row) {
        std::memcpy(out_i420 + off, dst[0] + row * stride_y, static_cast<size_t>(w));
        off += w;
    }
    const int cw = w / 2;
    const int ch = h / 2;
    for (int row = 0; row < ch; ++row) {
        std::memcpy(out_i420 + off, dst[1] + row * stride_uv, static_cast<size_t>(cw));
        off += cw;
    }
    for (int row = 0; row < ch; ++row) {
        std::memcpy(out_i420 + off, dst[2] + row * stride_uv, static_cast<size_t>(cw));
        off += cw;
    }
    if (out_width != nullptr) {
        *out_width = w;
    }
    if (out_height != nullptr) {
        *out_height = h;
    }
    return off;
#else
    (void)wrap;
    (void)annex_b;
    (void)annex_b_len;
    (void)out_i420;
    (void)out_cap;
    (void)out_width;
    (void)out_height;
    return -1;
#endif
}

}  // extern "C"
