//! [`Descriptor`], the 16-bit F X Y code that names everything in BUFR.

use std::fmt;

/// One BUFR descriptor: `F` (2 bits), `X` (6 bits) and `Y` (8 bits), as
/// section 3 stores it in two octets.
///
/// `F` says what the descriptor is: 0 a Table B element, 1 a replication, 2 a
/// Table C operator and 3 a Table D sequence. The WMO tables and eccodes write
/// a descriptor as the six-digit number `FXXYYY`, so 0 12 101 is `12101` and
/// 3 01 001 is `301001`; [`fxxyyy`](Self::fxxyyy) and
/// [`from_fxxyyy`](Self::from_fxxyyy) convert to and from that form.
///
/// Every value of the type is a descriptor the format can write: `X` is at
/// most 63 and `Y` at most 255. Descriptors order by `F`, then `X`, then `Y`,
/// which is the order of their `FXXYYY` numbers.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub struct Descriptor(u16);

impl Descriptor {
    /// The descriptor `F XX YYY`, or `None` when `f` is more than 3 or `x`
    /// more than 63, which the two octets can't hold.
    pub const fn new(f: u8, x: u8, y: u8) -> Option<Self> {
        if f > 3 || x > 63 {
            return None;
        }
        Some(Self(((f as u16) << 14) | ((x as u16) << 8) | y as u16))
    }

    /// The descriptor two octets of section 3 hold, most significant first.
    /// Every 16-bit value is one.
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits)
    }

    /// The two octets section 3 stores the descriptor as.
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// The descriptor the number `FXXYYY` writes, such as `12101` for
    /// 0 12 101. `None` for a number that isn't one: more than six digits,
    /// `F` more than 3, `X` more than 63 or `Y` more than 255.
    pub const fn from_fxxyyy(number: u32) -> Option<Self> {
        if number > 399_999 {
            return None;
        }
        let y = number % 1000;
        if y > 255 {
            return None;
        }
        Self::new(
            (number / 100_000) as u8,
            ((number / 1000) % 100) as u8,
            y as u8,
        )
    }

    /// The descriptor as the number `FXXYYY`, the form the WMO tables and
    /// eccodes key it by: `12101` for 0 12 101.
    pub const fn fxxyyy(self) -> u32 {
        self.f() as u32 * 100_000 + self.x() as u32 * 1000 + self.y() as u32
    }

    /// `F`: 0 for an element, 1 a replication, 2 an operator, 3 a sequence.
    pub const fn f(self) -> u8 {
        (self.0 >> 14) as u8
    }

    /// `X`: an element's or sequence's class, a replication's count of
    /// descriptors, or an operator's kind.
    pub const fn x(self) -> u8 {
        ((self.0 >> 8) & 0x3f) as u8
    }

    /// `Y`: the entry within the class, a fixed replication's count (0 for a
    /// delayed one), or an operator's operand.
    pub const fn y(self) -> u8 {
        (self.0 & 0xff) as u8
    }
}

/// `F XX YYY`, as the WMO tables write a descriptor in prose: `0 12 101`.
impl fmt::Display for Descriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:02} {:03}", self.f(), self.x(), self.y())
    }
}

impl fmt::Debug for Descriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Descriptor({self})")
    }
}

/// [`Descriptor::from_fxxyyy`] for the generated tables, which a build checks:
/// a number that isn't a descriptor stops compilation.
#[cfg(feature = "wmo-tables")]
pub(crate) const fn d(number: u32) -> Descriptor {
    match Descriptor::from_fxxyyy(number) {
        Some(descriptor) => descriptor,
        None => panic!("not an FXXYYY descriptor"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_parts_round_trip_through_both_forms() {
        let t = Descriptor::from_fxxyyy(12101).unwrap();
        assert_eq!((t.f(), t.x(), t.y()), (0, 12, 101));
        assert_eq!(t.bits(), (12 << 8) | 101);
        assert_eq!(t.fxxyyy(), 12101);
        assert_eq!(t.to_string(), "0 12 101");
        let s = Descriptor::new(3, 1, 1).unwrap();
        assert_eq!(s.fxxyyy(), 301001);
        assert_eq!(s.bits(), 0xC101);
        assert_eq!(Descriptor::from_bits(0xC101), s);
        assert_eq!(Descriptor::from_fxxyyy(363255).unwrap().bits(), 0xFFFF);
        for bits in [0u16, 1, 0x3fff, 0x4000, 0x8123, 0xffff] {
            let d = Descriptor::from_bits(bits);
            assert_eq!(Descriptor::from_fxxyyy(d.fxxyyy()), Some(d));
            assert_eq!(Descriptor::new(d.f(), d.x(), d.y()), Some(d));
        }
    }

    #[test]
    fn a_number_the_two_octets_cannot_hold_is_refused() {
        assert_eq!(Descriptor::new(4, 0, 0), None);
        assert_eq!(Descriptor::new(0, 64, 0), None);
        assert!(Descriptor::new(3, 63, 255).is_some());
        assert_eq!(Descriptor::from_fxxyyy(400_000), None);
        assert_eq!(Descriptor::from_fxxyyy(64_000), None);
        assert_eq!(Descriptor::from_fxxyyy(12_256), None);
        assert!(Descriptor::from_fxxyyy(12_255).is_some());
    }

    #[test]
    fn descriptors_order_as_their_numbers() {
        let mut numbers = [301001, 12101, 101000, 201132, 12103, 1, 363255];
        let mut descriptors: Vec<_> = numbers
            .iter()
            .map(|&n| Descriptor::from_fxxyyy(n).unwrap())
            .collect();
        numbers.sort_unstable();
        descriptors.sort_unstable();
        let back: Vec<_> = descriptors.iter().map(|d| d.fxxyyy()).collect();
        assert_eq!(back, numbers);
    }
}
