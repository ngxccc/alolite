#include <algorithm>
#include <cstdint>
#include <vector>

#ifdef HAS_WEBRTC_APM
#ifdef HAS_WEBRTC_APM_03
#include <webrtc/modules/audio_processing/include/audio_processing.h>
#else
#include <modules/audio_processing/include/audio_processing.h>
#endif

extern "C" {

struct AloliteApm {
    webrtc::AudioProcessing* apm;
    webrtc::StreamConfig config;
    int sample_rate;
    int channels;
};

void* alolite_apm_create(int sample_rate_hz, int channels, int aec_enabled, int ns_enabled, int hpf_enabled) {
#ifdef HAS_WEBRTC_APM_03
    webrtc::AudioProcessing* apm = webrtc::AudioProcessing::Create();
    if (!apm) {
        return nullptr;
    }

    apm->echo_cancellation()->enable_drift_compensation(false);
    apm->echo_cancellation()->Enable(aec_enabled != 0);
    apm->high_pass_filter()->Enable(hpf_enabled != 0);
    apm->noise_suppression()->set_level(webrtc::NoiseSuppression::kHigh);
    apm->noise_suppression()->Enable(ns_enabled != 0);
    apm->gain_control()->Enable(false);
#else
    webrtc::AudioProcessing* apm = webrtc::AudioProcessingBuilder().Create();
    if (!apm) {
        return nullptr;
    }

    webrtc::AudioProcessing::Config config;
    config.echo_canceller.enabled = (aec_enabled != 0);
    config.echo_canceller.mobile_mode = false;
    config.high_pass_filter.enabled = (hpf_enabled != 0);
    config.noise_suppression.enabled = (ns_enabled != 0);
    config.noise_suppression.level = webrtc::AudioProcessing::Config::NoiseSuppression::kHigh;
    config.gain_controller1.enabled = false;

    apm->ApplyConfig(config);
#endif

    AloliteApm* ctx = new AloliteApm();
    ctx->apm = apm;
    ctx->config = webrtc::StreamConfig(sample_rate_hz, channels);
    ctx->sample_rate = sample_rate_hz;
    ctx->channels = channels;
    return ctx;
}

int alolite_apm_process_render(void* handle, const int16_t* pcm, int num_samples) {
    if (!handle || !pcm) {
        return -1;
    }
    AloliteApm* ctx = static_cast<AloliteApm*>(handle);
    int frames_per_chunk = ctx->sample_rate / 100;
    int chunk_samples = frames_per_chunk * ctx->channels;
    if (chunk_samples <= 0) {
        return -1;
    }
#ifdef HAS_WEBRTC_APM_03
    std::vector<std::vector<float>> in_ch(ctx->channels, std::vector<float>(frames_per_chunk, 0.0f));
    std::vector<std::vector<float>> out_ch(ctx->channels, std::vector<float>(frames_per_chunk, 0.0f));
    std::vector<const float*> in_ptrs(ctx->channels);
    std::vector<float*> out_ptrs(ctx->channels);
    for (int ch = 0; ch < ctx->channels; ++ch) {
        in_ptrs[ch] = in_ch[ch].data();
        out_ptrs[ch] = out_ch[ch].data();
    }
    for (int offset = 0; offset + chunk_samples <= num_samples; offset += chunk_samples) {
        for (int i = 0; i < frames_per_chunk; ++i) {
            for (int ch = 0; ch < ctx->channels; ++ch) {
                in_ch[ch][i] = static_cast<float>(pcm[offset + i * ctx->channels + ch]) / 32768.0f;
            }
        }
        ctx->apm->ProcessReverseStream(in_ptrs.data(), ctx->config, ctx->config, out_ptrs.data());
    }
#else
    std::vector<int16_t> scratch_dest(chunk_samples, 0);
    for (int offset = 0; offset + chunk_samples <= num_samples; offset += chunk_samples) {
        ctx->apm->ProcessReverseStream(pcm + offset, ctx->config, ctx->config, scratch_dest.data());
    }
#endif
    return 0;
}

int alolite_apm_process_capture(void* handle, int16_t* pcm, int num_samples, int delay_ms) {
    if (!handle || !pcm) {
        return -1;
    }
    AloliteApm* ctx = static_cast<AloliteApm*>(handle);
    if (delay_ms >= 0) {
        ctx->apm->set_stream_delay_ms(delay_ms);
    }
    int frames_per_chunk = ctx->sample_rate / 100;
    int chunk_samples = frames_per_chunk * ctx->channels;
    if (chunk_samples <= 0) {
        return -1;
    }
#ifdef HAS_WEBRTC_APM_03
    std::vector<std::vector<float>> in_ch(ctx->channels, std::vector<float>(frames_per_chunk, 0.0f));
    std::vector<std::vector<float>> out_ch(ctx->channels, std::vector<float>(frames_per_chunk, 0.0f));
    std::vector<const float*> in_ptrs(ctx->channels);
    std::vector<float*> out_ptrs(ctx->channels);
    for (int ch = 0; ch < ctx->channels; ++ch) {
        in_ptrs[ch] = in_ch[ch].data();
        out_ptrs[ch] = out_ch[ch].data();
    }
    for (int offset = 0; offset + chunk_samples <= num_samples; offset += chunk_samples) {
        for (int i = 0; i < frames_per_chunk; ++i) {
            for (int ch = 0; ch < ctx->channels; ++ch) {
                in_ch[ch][i] = static_cast<float>(pcm[offset + i * ctx->channels + ch]) / 32768.0f;
            }
        }
        ctx->apm->ProcessStream(in_ptrs.data(), ctx->config, ctx->config, out_ptrs.data());
        for (int i = 0; i < frames_per_chunk; ++i) {
            for (int ch = 0; ch < ctx->channels; ++ch) {
                float s = std::clamp(out_ch[ch][i] * 32768.0f, -32768.0f, 32767.0f);
                pcm[offset + i * ctx->channels + ch] = static_cast<int16_t>(s);
            }
        }
    }
#else
    for (int offset = 0; offset + chunk_samples <= num_samples; offset += chunk_samples) {
        ctx->apm->ProcessStream(pcm + offset, ctx->config, ctx->config, pcm + offset);
    }
#endif
    return 0;
}

void alolite_apm_destroy(void* handle) {
    if (!handle) {
        return;
    }
    AloliteApm* ctx = static_cast<AloliteApm*>(handle);
    delete ctx->apm;
    delete ctx;
}

}

#else

extern "C" {

void* alolite_apm_create(int, int, int, int, int) {
    return nullptr;
}

int alolite_apm_process_render(void*, const int16_t*, int) {
    return 0;
}

int alolite_apm_process_capture(void*, int16_t*, int, int) {
    return 0;
}

void alolite_apm_destroy(void*) {
}

}

#endif
