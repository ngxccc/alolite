#include <cstdint>
#include <cstring>
#include <limits>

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

AloliteH264Encoder* alolite_h264_encoder_create_with_usage(
    int width,
    int height,
    int bitrate_bps,
    int fps,
    int screen_content
) {
#ifdef HAS_OPENH264
    if (width <= 0 || height <= 0 || (width & 1) != 0 || (height & 1) != 0) {
        return nullptr;
    }
    ISVCEncoder* enc = nullptr;
    if (WelsCreateSVCEncoder(&enc) != 0 || enc == nullptr) {
        return nullptr;
    }
    SEncParamExt param;
    std::memset(&param, 0, sizeof(param));
    enc->GetDefaultParams(&param);
    param.iUsageType =
        (screen_content != 0) ? SCREEN_CONTENT_REAL_TIME : CAMERA_VIDEO_REAL_TIME;
    param.fMaxFrameRate = static_cast<float>(fps > 0 ? fps : 24);
    param.iPicWidth = width;
    param.iPicHeight = height;
    const int target_bps = bitrate_bps > 0 ? bitrate_bps : 500000;
    param.iTargetBitrate = target_bps;
    param.iMaxBitrate = target_bps + (target_bps / 2);
    param.iRCMode = RC_BITRATE_MODE;
    param.uiIntraPeriod = 120;
    param.iMultipleThreadIdc = 2;
    param.bEnableFrameSkip = true;
    param.bPrefixNalAddingCtrl = false;
    param.iSpatialLayerNum = 1;
    param.sSpatialLayers[0].iVideoWidth = width;
    param.sSpatialLayers[0].iVideoHeight = height;
    param.sSpatialLayers[0].fFrameRate = param.fMaxFrameRate;
    param.sSpatialLayers[0].iSpatialBitrate = target_bps;
    param.sSpatialLayers[0].iMaxSpatialBitrate = param.iMaxBitrate;
    if (enc->InitializeExt(&param) != cmResultSuccess) {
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
    (void)screen_content;
    return nullptr;
#endif
}

AloliteH264Encoder* alolite_h264_encoder_create(int width, int height, int bitrate_bps, int fps) {
    return alolite_h264_encoder_create_with_usage(width, height, bitrate_bps, fps, 0);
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

int alolite_h264_encoder_set_bitrate(AloliteH264Encoder* wrap, int bitrate_bps) {
#ifdef HAS_OPENH264
    if (wrap == nullptr || wrap->enc == nullptr || bitrate_bps <= 0) {
        return -1;
    }
    SBitrateInfo info;
    std::memset(&info, 0, sizeof(info));
    info.iLayer = SPATIAL_LAYER_ALL;
    info.iBitrate = bitrate_bps;
    return (wrap->enc->SetOption(ENCODER_OPTION_BITRATE, &info) == cmResultSuccess) ? 0 : -1;
#else
    (void)wrap;
    (void)bitrate_bps;
    return -1;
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
    if (wrap == nullptr || wrap->enc == nullptr || i420_data == nullptr || out_buf == nullptr ||
        i420_len <= 0 || out_cap <= 0) {
        return -1;
    }
    if (wrap->width <= 0 || wrap->height <= 0 || (wrap->width & 1) != 0 ||
        (wrap->height & 1) != 0) {
        return -1;
    }
    const size_t w = static_cast<size_t>(wrap->width);
    const size_t h = static_cast<size_t>(wrap->height);
    if (w > std::numeric_limits<size_t>::max() / h) {
        return -1;
    }
    const size_t y_plane = w * h;
    const size_t uv_plane = (w / 2) * (h / 2);
    if (uv_plane > (std::numeric_limits<size_t>::max() - y_plane) / 2) {
        return -1;
    }
    const size_t expected_i420 = y_plane + 2 * uv_plane;
    if (static_cast<size_t>(i420_len) < expected_i420) {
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

    size_t written = 0;
    const size_t cap = static_cast<size_t>(out_cap);
    for (int i = 0; i < info.iLayerNum; ++i) {
        const SLayerBSInfo& layer = info.sLayerInfo[i];
        if (layer.iNalCount < 0 || layer.pNalLengthInByte == nullptr || layer.pBsBuf == nullptr) {
            return -1;
        }
        size_t layer_bytes = 0;
        for (int n = 0; n < layer.iNalCount; ++n) {
            const int nal_len = layer.pNalLengthInByte[n];
            if (nal_len < 0) {
                return -1;
            }
            const size_t nl = static_cast<size_t>(nal_len);
            if (nl > std::numeric_limits<size_t>::max() - layer_bytes) {
                return -1;
            }
            layer_bytes += nl;
        }
        if (layer_bytes > cap - written) {
            return -2;
        }
        if (layer_bytes > 0) {
            std::memcpy(out_buf + written, layer.pBsBuf, layer_bytes);
            written += layer_bytes;
        }
    }
    if (written > static_cast<size_t>(std::numeric_limits<int>::max())) {
        return -1;
    }
    if (out_is_keyframe != nullptr) {
        *out_is_keyframe = (info.eFrameType == videoFrameTypeIDR) ? 1 : 0;
    }
    return static_cast<int>(written);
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
    if (wrap == nullptr || wrap->dec == nullptr || annex_b == nullptr || out_i420 == nullptr ||
        out_cap <= 0) {
        return -1;
    }
    if (annex_b_len <= 0) {
        return 0;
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
    if (w <= 0 || h <= 0 || (w & 1) != 0 || (h & 1) != 0) {
        return -1;
    }
    if (dst[0] == nullptr || dst[1] == nullptr || dst[2] == nullptr) {
        return -1;
    }
    if (stride_y < w || stride_uv < (w / 2)) {
        return -1;
    }
    const size_t uw = static_cast<size_t>(w);
    const size_t uh = static_cast<size_t>(h);
    if (uw > std::numeric_limits<size_t>::max() / uh) {
        return -1;
    }
    const size_t y_plane = uw * uh;
    const size_t cw = uw / 2;
    const size_t ch = uh / 2;
    const size_t uv_plane = cw * ch;
    if (uv_plane > (std::numeric_limits<size_t>::max() - y_plane) / 2) {
        return -1;
    }
    const size_t needed = y_plane + 2 * uv_plane;
    if (out_width != nullptr) {
        *out_width = w;
    }
    if (out_height != nullptr) {
        *out_height = h;
    }
    if (needed > static_cast<size_t>(out_cap) ||
        needed > static_cast<size_t>(std::numeric_limits<int>::max())) {
        return -2;
    }

    size_t off = 0;
    const size_t sy = static_cast<size_t>(stride_y);
    const size_t suv = static_cast<size_t>(stride_uv);
    for (size_t row = 0; row < uh; ++row) {
        std::memcpy(out_i420 + off, dst[0] + row * sy, uw);
        off += uw;
    }
    for (size_t row = 0; row < ch; ++row) {
        std::memcpy(out_i420 + off, dst[1] + row * suv, cw);
        off += cw;
    }
    for (size_t row = 0; row < ch; ++row) {
        std::memcpy(out_i420 + off, dst[2] + row * suv, cw);
        off += cw;
    }
    return static_cast<int>(off);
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
