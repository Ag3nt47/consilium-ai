#pragma once
#include <stdint.h>
typedef void (__cdecl *consilium_audio_ready)(void*);
typedef void (__cdecl *consilium_audio_packet)(const int16_t*, uint32_t, uint32_t, void*);
typedef int (__cdecl *consilium_audio_stopped)(void*);
extern "C" int32_t __cdecl consilium_capture_own_audio(
    uint32_t, consilium_audio_ready, consilium_audio_packet,
    consilium_audio_stopped, void*, uint32_t*) noexcept;
