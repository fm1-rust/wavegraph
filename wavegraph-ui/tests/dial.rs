//! Regressions for the FM-1's quantized pointer and its clipped strip renderer.
use wavegraph_ui::{Point, dial_pointer};

#[cfg(feature = "embedded-graphics")]
fn clear_surface<P: wavegraph_ui::NativePainter>(
    painter: &mut P,
    color: P::Color,
) -> Result<wavegraph_ui::Rect, P::Error> {
    use wavegraph_ui::Surface;

    let target = painter.target_mut();
    target.clear(color)?;
    Ok(target.bounds())
}

#[test]
fn pointer_stops_at_each_end_of_the_sweep() {
    assert_eq!(dial_pointer(255, 0), Point::new(-5, 5));
    assert_eq!(dial_pointer(7, 127), Point::new(-5, 5));
    assert_eq!(dial_pointer(8, 127), Point::new(-6, 4));
    assert_eq!(dial_pointer(64, 127), Point::new(0, -7));
    assert_eq!(dial_pointer(255, 127), Point::new(5, 5));
}

#[cfg(feature = "embedded-graphics")]
#[test]
fn native_and_shared_operations_use_the_same_clip() {
    use wavegraph_ui::embedded_graphics::{
        draw_target::DrawTargetExt,
        geometry::{Point as EgPoint, Size},
        mock_display::MockDisplay,
        pixelcolor::{Rgb565, RgbColor},
        prelude::{Drawable, Primitive},
        primitives::{Line, PrimitiveStyle, Rectangle},
    };
    use wavegraph_ui::{Dial, DialColors, Paint, Rect, embedded::Embedded};

    let mut display = MockDisplay::new();
    display.set_allow_overdraw(true);
    let clip = Rectangle::new(EgPoint::new(0, 28), Size::new(64, 8));
    let mut strip = display.clipped(&clip);
    let mut painter = Embedded::new(&mut strip);
    assert_eq!(
        clear_surface(&mut painter, Rgb565::BLACK),
        Ok(Rect {
            origin: Point::new(0, 28),
            width: 64,
            height: 8,
        })
    );
    let dial = Dial {
        center: Point::new(32, 32),
        scale: 2,
        pointer: dial_pointer(1, 2),
        colors: DialColors {
            shadow: Rgb565::BLACK,
            skirt: Rgb565::RED,
            bevel: Rgb565::GREEN,
            cap: Rgb565::BLUE,
            tick: Rgb565::WHITE,
            pointer: Rgb565::WHITE,
        },
    };
    dial.paint(&mut painter)
        .expect("mock display is infallible");
    Line::new(EgPoint::new(36, 25), EgPoint::new(36, 35))
        .into_styled(PrimitiveStyle::with_stroke(Rgb565::RED, 1))
        .draw(painter.target_mut())
        .expect("mock display is infallible");
    dial.paint_marker(&mut painter, Point::new(2, 0), Rgb565::GREEN)
        .expect("mock display is infallible");
    assert_eq!(display.get_pixel(EgPoint::new(0, 28)), Some(Rgb565::BLACK));
    assert_eq!(display.get_pixel(EgPoint::new(36, 27)), None);
    assert_eq!(display.get_pixel(EgPoint::new(36, 28)), Some(Rgb565::RED));
    assert_eq!(display.get_pixel(EgPoint::new(36, 32)), Some(Rgb565::GREEN));
    assert_eq!(display.get_pixel(EgPoint::new(41, 35)), Some(Rgb565::GREEN));
    assert_eq!(display.get_pixel(EgPoint::new(42, 35)), Some(Rgb565::BLUE));
    assert_eq!(display.get_pixel(EgPoint::new(36, 36)), None);
}

#[cfg(feature = "embedded-graphics")]
#[test]
fn surface_preserves_native_extents_and_clear_error() {
    use wavegraph_ui::embedded_graphics::{
        geometry::{Dimensions, Point as EgPoint, Size},
        pixelcolor::BinaryColor,
        prelude::{DrawTarget, Pixel},
        primitives::Rectangle,
    };
    use wavegraph_ui::{Rect, Surface, embedded::Embedded};

    struct Target;

    impl Dimensions for Target {
        fn bounding_box(&self) -> Rectangle {
            Rectangle::new(EgPoint::new(-80_000, -3), Size::new(100_000, 2))
        }
    }

    impl DrawTarget for Target {
        type Color = BinaryColor;
        type Error = BinaryColor;

        fn draw_iter<I: IntoIterator<Item = Pixel<Self::Color>>>(
            &mut self,
            _: I,
        ) -> Result<(), Self::Error> {
            Ok(())
        }

        fn clear(&mut self, color: BinaryColor) -> Result<(), Self::Error> {
            Err(color)
        }
    }

    let mut target = Target;
    assert_eq!(
        target.bounds(),
        Rect {
            origin: Point::new(-80_000, -3),
            width: 100_000,
            height: 2,
        }
    );
    let mut painter = Embedded::new(&mut target);
    assert_eq!(
        clear_surface(&mut painter, BinaryColor::On),
        Err(BinaryColor::On)
    );
}
