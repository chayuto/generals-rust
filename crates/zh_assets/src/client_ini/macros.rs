//! `ini_block!`: declares a block's data struct and its `FieldParse` table together.
//!
//! Each line is `"FieldName" => rust_field: Type = kind(args)`, the C++ token, the member
//! and the `INI::parse*` function the reference table names. Field names match without
//! regard to case, as `INI::initFromINI` does (`stricmp`).

/// One `INI::parse*` call on a member.
macro_rules! ini_kind {
    ($ini:ident, $dst:expr, real) => { $ini.parse_real(&mut $dst) };
    ($ini:ident, $dst:expr, positive_real) => { $ini.parse_positive_non_zero_real(&mut $dst) };
    ($ini:ident, $dst:expr, int) => { $ini.parse_int(&mut $dst) };
    ($ini:ident, $dst:expr, uint) => { $ini.parse_unsigned_int(&mut $dst) };
    ($ini:ident, $dst:expr, short) => { $ini.parse_short(&mut $dst) };
    ($ini:ident, $dst:expr, ushort) => { $ini.parse_unsigned_short(&mut $dst) };
    ($ini:ident, $dst:expr, ubyte) => { $ini.parse_unsigned_byte(&mut $dst) };
    ($ini:ident, $dst:expr, bool) => { $ini.parse_bool(&mut $dst) };
    ($ini:ident, $dst:expr, string) => { $ini.parse_ascii_string(&mut $dst) };
    ($ini:ident, $dst:expr, qstring) => { $ini.parse_quoted_ascii_string(&mut $dst) };
    ($ini:ident, $dst:expr, strings) => { $ini.parse_ascii_string_vector(&mut $dst) };
    ($ini:ident, $dst:expr, strings_append) => { $ini.parse_ascii_string_vector_append(&mut $dst) };
    ($ini:ident, $dst:expr, sounds) => { $ini.parse_sounds_list(&mut $dst) };
    ($ini:ident, $dst:expr, percent) => { $ini.parse_percent_to_real(&mut $dst) };
    ($ini:ident, $dst:expr, angle) => { $ini.parse_angle_real(&mut $dst) };
    ($ini:ident, $dst:expr, angular_velocity) => { $ini.parse_angular_velocity_real(&mut $dst) };
    ($ini:ident, $dst:expr, velocity) => { $ini.parse_velocity_real(&mut $dst) };
    ($ini:ident, $dst:expr, acceleration) => { $ini.parse_acceleration_real(&mut $dst) };
    ($ini:ident, $dst:expr, duration_real) => { $ini.parse_duration_real(&mut $dst) };
    ($ini:ident, $dst:expr, duration_uint) => { $ini.parse_duration_unsigned_int(&mut $dst) };
    ($ini:ident, $dst:expr, duration_ushort) => { $ini.parse_duration_unsigned_short(&mut $dst) };
    ($ini:ident, $dst:expr, rgb) => { $ini.parse_rgb_color(&mut $dst) };
    ($ini:ident, $dst:expr, rgba_int) => { $ini.parse_rgba_color_int(&mut $dst) };
    ($ini:ident, $dst:expr, color) => { $ini.parse_color_int(&mut $dst) };
    ($ini:ident, $dst:expr, coord2d) => { $ini.parse_coord2d(&mut $dst) };
    ($ini:ident, $dst:expr, coord3d) => { $ini.parse_coord3d(&mut $dst) };
    ($ini:ident, $dst:expr, icoord2d) => { $ini.parse_icoord2d(&mut $dst) };
    ($ini:ident, $dst:expr, random) => { $ini.parse_game_client_random_variable(&mut $dst) };
    ($ini:ident, $dst:expr, index($names:expr)) => { $ini.parse_index_list(&mut $dst, &$names) };
    ($ini:ident, $dst:expr, byte_index($names:expr)) => { $ini.parse_byte_sized_index_list(&mut $dst, &$names) };
    ($ini:ident, $dst:expr, lookup($table:expr)) => { $ini.parse_lookup_list(&mut $dst, &$table) };
    ($ini:ident, $dst:expr, bits($names:expr)) => { $ini.parse_bit_string32(&mut $dst, &$names) };
    ($ini:ident, $dst:expr, with($f:expr)) => { ($f)($ini, &mut $dst) };
}

macro_rules! ini_block {
    (
        $(#[$meta:meta])*
        pub struct $S:ident {
            $( $name:literal => $field:ident : $ty:ty = $kind:ident $(( $($arg:tt)* ))? ),* $(,)?
            $( ; $( $efield:ident : $ety:ty ),* $(,)? )?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default)]
        pub struct $S {
            $( pub $field: $ty, )*
            $( $( pub $efield: $ety, )* )?
        }

        impl $S {
            /// Reads one field line if `field` is one of this table's tokens.
            #[allow(unused_variables)]
            pub fn parse_field(
                &mut self,
                field: &str,
                ini: &mut zh_common::ini::IniReader<'_>,
            ) -> Result<bool, zh_common::ini::IniError> {
                $(
                    if field.eq_ignore_ascii_case($name) {
                        ini_kind!(ini, self.$field, $kind $(( $($arg)* ))?)?;
                        return Ok(true);
                    }
                )*
                Ok(false)
            }

            /// `INI::initFromINI`: fields up to `End`; an unknown token is an error.
            pub fn init_from_ini(
                &mut self,
                ini: &mut zh_common::ini::IniReader<'_>,
            ) -> Result<(), zh_common::ini::IniError> {
                ini.read_block_fields(|field, ini| {
                    if self.parse_field(field, ini)? {
                        Ok(())
                    } else {
                        Err(zh_common::ini::IniError::UnknownToken)
                    }
                })
            }

            /// Every C++ token of the table, in order.
            pub const TOKENS: &'static [&'static str] = &[ $( $name ),* ];
        }
    };
}
