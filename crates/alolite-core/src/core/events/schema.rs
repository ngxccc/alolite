/// Single-source-of-truth schema generating `CoreEvent`, `CoreEventDto`,
/// `From<CoreEvent> for CoreEventDto`, and `CoreEvent::should_forward_to_frontend`.
/// Supports `struct`, `tuple`, `unit`, `wrap`, `host` (CoreEvent-only), and `adapt` variants.
macro_rules! define_core_events {
    // Base case: emit both enums, `From<CoreEvent> for CoreEventDto`, and `should_forward_to_frontend`.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:pat),* $(,)?]
        rest: []
    ) => {
        #[derive(Debug, Clone)]
        pub enum CoreEvent {
            $($core)*
        }

        #[derive(Debug, Clone, Serialize)]
        #[cfg_attr(feature = "typegen", derive(specta::Type))]
        #[serde(tag = "type", content = "payload")]
        pub enum CoreEventDto {
            $($dto)*
        }

        impl From<CoreEvent> for CoreEventDto {
            fn from(ev: CoreEvent) -> Self {
                match ev {
                    $($from)*
                }
            }
        }

        impl CoreEvent {
            /// Returns `false` for desktop-internal events that should not be re-emitted to the webview.
            pub fn should_forward_to_frontend(&self) -> bool {
                !matches!(self, $($host)|*)
            }
        }
    };

    // 1:1 struct variant.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            struct $name:ident {
                $( $(#[dto($dto_meta:meta)])* $field:ident : $ty:ty ),* $(,)?
            } $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name { $($field: $ty,)* },
            ]
            dto: [
                $($dto)*
                $name {
                    $(
                        $(#[$dto_meta])*
                        $field: $ty,
                    )*
                },
            ]
            from: [
                $($from)*
                CoreEvent::$name { $($field),* } => Self::$name { $($field),* },
            ]
            host: [$($host)*]
            rest: [$($($rest)*)?]
        );
    };

    // 1:1 tuple variant.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            tuple $name:ident($ty:ty) $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name($ty),
            ]
            dto: [
                $($dto)*
                $name($ty),
            ]
            from: [
                $($from)*
                CoreEvent::$name(value) => Self::$name(value),
            ]
            host: [$($host)*]
            rest: [$($($rest)*)?]
        );
    };

    // 1:1 unit variant.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            unit $name:ident $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name,
            ]
            dto: [
                $($dto)*
                $name,
            ]
            from: [
                $($from)*
                CoreEvent::$name => Self::$name,
            ]
            host: [$($host)*]
            rest: [$($($rest)*)?]
        );
    };

    // Tuple on CoreEvent -> single-field struct on CoreEventDto.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            wrap $name:ident($ty:ty) => $field:ident $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name($ty),
            ]
            dto: [
                $($dto)*
                $name { $field: $ty },
            ]
            from: [
                $($from)*
                CoreEvent::$name($field) => Self::$name { $field },
            ]
            host: [$($host)*]
            rest: [$($($rest)*)?]
        );
    };

    // Host-internal tuple variant (CoreEvent only).
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            host $name:ident($ty:ty) => |$bind:ident| $fallback:expr $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name($ty),
            ]
            dto: [$($dto)*]
            from: [
                $($from)*
                CoreEvent::$name($bind) => $fallback,
            ]
            host: [$($host)* Self::$name(_),]
            rest: [$($($rest)*)?]
        );
    };

    // Host-internal struct variant (CoreEvent only).
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            host $name:ident {
                $($field:ident : $ty:ty),* $(,)?
            } => $fallback:expr $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name { $($field: $ty,)* },
            ]
            dto: [$($dto)*]
            from: [
                $($from)*
                CoreEvent::$name { .. } => $fallback,
            ]
            host: [$($host)* Self::$name { .. },]
            rest: [$($($rest)*)?]
        );
    };

    // Adapting struct variant.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            adapt $name:ident {
                core { $($cf:ident : $cty:ty),* $(,)? }
                dto { $( $(#[$dmeta:meta])* $df:ident : $dty:ty ),* $(,)? }
                from |$($bind:ident),*| => $body:expr
            } $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name { $($cf: $cty,)* },
            ]
            dto: [
                $($dto)*
                $name {
                    $(
                        $(#[$dmeta])*
                        $df: $dty,
                    )*
                },
            ]
            from: [
                $($from)*
                CoreEvent::$name { $($bind),* } => $body,
            ]
            host: [$($host)*]
            rest: [$($($rest)*)?]
        );
    };

    // Adapting tuple variant.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            adapt $name:ident($cty:ty) {
                dto { $( $(#[$dmeta:meta])* $df:ident : $dty:ty ),* $(,)? }
                from |$bind:ident| => $body:expr
            } $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name($cty),
            ]
            dto: [
                $($dto)*
                $name {
                    $(
                        $(#[$dmeta])*
                        $df: $dty,
                    )*
                },
            ]
            from: [
                $($from)*
                CoreEvent::$name($bind) => $body,
            ]
            host: [$($host)*]
            rest: [$($($rest)*)?]
        );
    };

    ($($tokens:tt)*) => {
        define_core_events!(@munch
            core: []
            dto: []
            from: []
            host: []
            rest: [$($tokens)*]
        );
    };
}
