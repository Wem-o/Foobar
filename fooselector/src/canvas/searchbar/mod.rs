//! This module implements a searchbar widget. 

use std::{fmt::Debug, range::{Range, RangeInclusive}};

use iced::{
    Border, Color, Element, Font, Length, Padding, Pixels, Point, Rectangle, Renderer, Shadow, Size, Theme, advanced::{
        Text, layout::Node, renderer::Quad, text::{Paragraph as _, paragraph::Plain}, widget::tree::{self, Tag}
    }, keyboard::{Modifiers, key::Named}, widget::text::LineHeight,
};
use iced::advanced::graphics::text::Paragraph;
// Trait magic
use iced::advanced::{Renderer as _, text::Renderer as _};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Direction {
    Left, 
    Right
}
impl TryFrom<&iced::keyboard::Key> for Direction {
    type Error = &'static str;
    
    fn try_from(value: &iced::keyboard::Key) -> Result<Self, Self::Error> {
        match value {
            iced::keyboard::Key::Named(Named::ArrowLeft) => Ok(Self::Left),
            iced::keyboard::Key::Named(Named::ArrowRight) => Ok(Self::Right),
            _ => Err("Failed to convert a key into direction!")
        }
    }
}

#[derive(Debug, Copy, Clone)]
enum CursorState {
    /// The cursor is selecting [`.0`; `.1`] area. If .2 is true that means 
    /// that if the selection ends by pressing esacpe the cursor should be 
    /// sent to the begining (the selection was started from the back).
    Selecting(usize, usize, bool),
    /// The cursor is before the `.0`th byte in the content
    AtCharacter(usize)
}
impl Default for CursorState {
    fn default() -> Self {
        Self::AtCharacter(0)
    }
}
impl CursorState {
    pub fn validate(self) -> Self {
        if let Self::Selecting(start, end, _) = self && start >= end {
            Self::AtCharacter(end)
        } else { self }
    }
    
    pub fn character_entered(&self, length: usize) -> Self {
        match self {
            Self::AtCharacter(position) => Self::AtCharacter(position + length),
            Self::Selecting(start, _, _) => Self::AtCharacter(start + length)
        }
    }

    pub fn deleting(&self, is_backspace: bool, length: usize) -> Self {
        match (self, is_backspace) {
            (CursorState::AtCharacter(pos), true) => Self::AtCharacter(pos - length),
            (CursorState::AtCharacter(_), false) => *self,
            
            (CursorState::Selecting(_, end, _), _) => 
                Self::AtCharacter(*end - length)
        }
    }

    /// Replicates the action when escape is pressed. This cancels any selection.
    /// 
    /// Note: due to this function getting no information about the 
    /// string, it's the caller's responisbility to verify whether 
    /// the set position is a valid utf8 position or grapheme.
    pub fn escape_pressed(&self) -> Self {
        match *self {
            CursorState::AtCharacter(_) => *self,
            CursorState::Selecting(start, end, selection_started_from_back) => {
                if selection_started_from_back {Self::AtCharacter(start)}
                else {Self::AtCharacter(end)}
            }
        }
    }
}

#[derive(Debug, Default)]
struct SearchbarState {
    pub paragraph: Plain<Paragraph>,
    content: String,
    
    pub cursor_state: CursorState,

    text_max_width: f32
}
impl SearchbarState {
    fn update_paragraph(&mut self, params: &Searchbar) -> bool {
        self.paragraph.update( Text {
            content: &self.content,
            bounds: Size::new(self.text_max_width, f32::MAX),
            size: params.font_size,
            line_height: params.line_height,
            font: params.font.unwrap_or(Font::DEFAULT),
            wrapping: iced::widget::text::Wrapping::None,
            align_x: iced::widget::text::Alignment::Left,
            align_y: iced::alignment::Vertical::Top,
            hint_factor: None,
            shaping: iced::widget::text::Shaping::Auto
        })
    }
    
    pub fn keypress(&mut self, params: &Searchbar, str: &str) {
        // println!("key pressed: {str}");
        
        match self.cursor_state {
            CursorState::AtCharacter(pos) => {
                self.content.insert_str(pos, str);
                self.cursor_state = self.cursor_state.character_entered(str.len());
            }
            CursorState::Selecting(start, end, _) => {
                self.content.replace_range(start..end, str);
                self.cursor_state = self.cursor_state.character_entered(str.len());
            }
        }

        self.update_paragraph(params);
    }

    pub fn delete(&mut self, params: &Searchbar, is_backspace: bool) {
        if self.content.is_empty() {return;}
        
        match (self.cursor_state, is_backspace) {
            (CursorState::AtCharacter(pos), true) => {
                if pos == 0 {return;}

                match self.content[..pos].graphemes(true).last() {
                    None => return,
                    Some(str) => {
                        let length = str.len();

                        self.content.replace_range((pos - 1) .. pos, "");
                        self.cursor_state = 
                            self.cursor_state.deleting(true, length);
                    }
                }
            }
            (CursorState::AtCharacter(pos), false) => {
                if pos == self.content.len() {return;}

                match self.content[pos..].graphemes(true).next() {
                    None => return,
                    Some(str) => self.content
                        .replace_range(pos..pos + str.len(), "")
                }
            }
            (CursorState::Selecting(start, end, _), _) => {
                self.content.replace_range(start..end, "");

                self.cursor_state = CursorState::AtCharacter(start);
            }
        }

        self.update_paragraph(params);
    }

    pub fn escape_pressed(&mut self) {
        self.cursor_state.escape_pressed();
    }

    const CTRL_JUMP_STOPS: [char; 9] = [' ', '-', '—', '–', '_', ':', '=', '(', ')'];

    /// A helper function for finding the next grapheme, 
    /// and a bunch of other stuff.
    /// 
    /// Str is what this function operates on. If rev is true reversed. 
    /// 
    /// Or is returned if it cannot find next next grapheme (we're at the 
    /// start or the end of the string)
    /// 
    /// If op is Some: 1. Or is returned if the next grapheme cannot be found, 
    /// 2. if a grapheme can be found: .0 +/- grapheme_pos is perfromed. 
    /// + if .1 is true, - otherwise
    fn next_grapheme_or_maybe_op(
        str: &str, rev: bool, or: usize, op: Option<(usize, bool)>
    ) -> usize {
        let mut str = str.graphemes(true);

        let next = if rev {
            str.rev().next()
        } else {
            str.next()
        };

        match (next, op) {
            (None, _) => or,
            (Some(str), None) => str.len(),
            (Some(str), Some((num, false))) => {
                num - str.len()
            }
            (Some(str), Some((num, true))) => {
                num + str.len()
            }
        }
    }

    fn cut_starting_space(str: &str, offset: usize, is_left: bool) -> (&str, usize) {
        if !is_left && str.chars().nth(0).unwrap_or('\0') == ' ' 
        {
            (&str[1..], offset + 1)
        } else { (str, offset) }
    }
    
    fn selection_cursor_handler(
        start: usize, end: usize, from_back: bool, 
        control: bool, shift: bool, direction: Direction,
        content: &str,
    ) -> CursorState {
        let is_left = direction == Direction::Left;

        // !from_back && is_left => rfind, subtract from the back
        let offset = 
            if !is_left && from_back {content[..start].len()}
            else if !is_left {content[..end].len()}
            else {0}
        ;
        
        let content: &str =
            if !is_left && from_back {&content[start..]}
            else if !is_left {&content[end..]}
            else if is_left && from_back {&content[..start]}
            else {&content[..end]}
        ;

        
        let find_fn: fn(&str, [char; 9]) -> Option<usize> = 
            if is_left { str::rfind } else { str::find };
        
        CursorState::validate(match (control, shift) {
            (true, false) => CursorState::AtCharacter(
                find_fn(content, Self::CTRL_JUMP_STOPS)
                    .unwrap_or(if is_left {0} else {end})
            ),
            (false, true) => {
                let new_grapheme_pos = Self::next_grapheme_or_maybe_op(
                    content, 
                    !is_left,
                    if is_left {0} else {end}, 
                    match (is_left, from_back) {
                        // Left, from back => add 1 to the start of the selection 
                        (true, true) => Some((start, false)),
                        // Left, going forawrd => remove 1 from the end of the selection
                        (true, false) => Some((end, false)),
                        // Right, from back => remove 1 from the start
                        (false, true) => Some((start, true)),
                        // Right, going forward => Add one to end
                        (false, false) => Some((end, true))
                    }
                );

                // println!("New grapheme pos is: {new_grapheme_pos}, start: {start}, end: {end}, from back {from_back}");

                let (start, end) = match (is_left, from_back) {
                    // Left, from back => add 1 to the start of the selection 
                    (true, true) => (new_grapheme_pos, end),
                    // Right, from back => remove 1 from the start
                    (false, true) => (new_grapheme_pos, end),
                    
                    // Left, going forawrd => remove 1 from the end of the selection
                    (true, false) => (start, new_grapheme_pos),
                    // Right, going forward => Add one to end
                    (false, false) => (start, new_grapheme_pos)
                };
                
                CursorState::Selecting(
                    start,
                    end,
                    from_back
                )
            }
            (true, true) => {
                let (content, offset) = 
                    Self::cut_starting_space(content, offset, is_left);

                // println!("SHIFT + CTRL pressed. Start: {start}, end: {end}, from_back: {from_back}, Offset: {offset}, \'{content}\'");
                
                let new_grapheme_pos = find_fn(content, Self::CTRL_JUMP_STOPS)
                    .map(|pos| if !is_left {pos + offset} else { pos })
                    .unwrap_or(if is_left {0} else {content.len() + offset});

                // println!("\tGrapheme position {new_grapheme_pos}");

                let (start, end) = match (is_left, from_back) {
                    // Left, from back => add 1 to the start of the selection 
                    (true, true) => (new_grapheme_pos, end),
                    // Right, going forward => Add one to end
                    (false, false) => (start, new_grapheme_pos),
                        
                    // Left, going forawrd => remove 1 from the end of the selection
                    (true, false) => (start, new_grapheme_pos),
                    // Right, from back => remove 1 from the start
                    (false, true) => (new_grapheme_pos, end)
                };

                CursorState::Selecting(
                    start, 
                    end,
                    from_back
                )
            },
            (false, false) => CursorState::AtCharacter(if is_left {start} else {end})
        })
    }

    fn normal_cursor_handler(
       pos: usize, control: bool, shift: bool, direction: Direction, 
       offset: usize, content: &str
    ) -> CursorState {
        let is_left = direction == Direction::Left;

        let find_fn: fn(&str, [char; 9]) -> Option<usize> = 
            if is_left {
                str::rfind
            } else {
                str::find
            };
        
            CursorState::validate(match (control, shift) {
            (true, true) => {
                let (content, offset) = 
                    Self::cut_starting_space(content, offset, is_left);
                
                let new_grapheme_pos = find_fn(content, Self::CTRL_JUMP_STOPS)
                    .map(|pos| if is_left {pos} else {pos + offset})
                    .unwrap_or(if is_left {0} else {content.len() + offset});

                CursorState::Selecting(
                    if is_left {new_grapheme_pos} else {pos},
                    if !is_left {new_grapheme_pos} else {pos},
                    is_left
                )
            }
            (false, true) => {
                let new_grapheme_pos = Self::next_grapheme_or_maybe_op(
                    content, 
                    is_left,
                    if is_left {0} else {pos},
                    Some((pos, !is_left))
                );
                
                CursorState::Selecting(
                    if is_left {new_grapheme_pos} else {pos},
                    if !is_left {new_grapheme_pos} else {pos},
                    is_left
                )
            }
            (true, false) => {
                let (content, offset) = 
                    Self::cut_starting_space(content, offset, is_left);

                CursorState::AtCharacter(                
                    find_fn(content, Self::CTRL_JUMP_STOPS)
                        .map(|pos| if is_left {pos} else {pos + offset})
                        .unwrap_or(if is_left {0} else {content.len() + offset})
                )
            }
            (false, false) => CursorState::AtCharacter(
                Self::next_grapheme_or_maybe_op(
                    content, is_left, 
                    if is_left {0} else {pos}, 
                    Some((pos, !is_left))
            ))
        })
    }
    
    pub fn move_cursor(
        &mut self, 
        direction: impl TryInto<Direction, Error: Debug>, 
        mods: &Modifiers
    ) {
        let direction: Direction = direction
            .try_into()
            .unwrap();

        let control = mods.control();
        let shift = mods.shift();

        // If control is pressed: skip to the next whitespace _ - EM EN 
        // If control and shift is pressed: advance the selection to the next whitespace ...
        // If shift is pressed: start selecting / continue selecting

        self.cursor_state = match (self.cursor_state, direction) {
            (CursorState::Selecting(start, end, from_back), direction) => {
                Self::selection_cursor_handler(
                    start, end, from_back, control, shift, direction, &self.content
                )
            }
            (CursorState::AtCharacter(pos), direction) => 
                Self::normal_cursor_handler(
                    pos, control, shift, direction, 
                    if direction == Direction::Right {self.content[..pos].len()} 
                        else {0},
                    if direction == Direction::Left {&self.content[..pos]}
                        else {&self.content[pos..]}
            )
        }
    }
}

#[derive(Debug, Clone)]
pub struct Searchbar {
    pub placeholder: &'static str,

    /// The color of the text. If none is given the theme's default
    /// is used
    pub text_color: Option<Color>,
    pub font: Option<Font>,
    pub font_size: Pixels,
    pub line_height: LineHeight,

    pub cursor_color: Option<Color>,
    pub cursor_selection_tail_color: Option<Color>,

    pub cursor_width: f32,
    pub cursor_height_multiplier: f32,

    /// The border of the bar
    pub border: Border,
    /// The background color of the bar (if none the theme's background is used)
    pub bar_color: Option<Color>,
    pub box_shadow: Option<Shadow>,
    
    /// The padding between the canva's bounds and the bar
    pub padding: Padding,
    /// The padding between the the text and the bar
    pub inner_padding: Padding,
}

impl<Message> iced::advanced::Widget<Message, Theme, Renderer> for Searchbar 
{
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        Tag::of::<SearchbarState>()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        tree::State::new(SearchbarState::default())
    }
    
    fn size(&self) -> Size<iced::Length> {
        Size { height: Length::Shrink, width: Length::Fill }
    }

    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        _renderer: &Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node
    {
        let bounds = limits.max();
        
        // A shortcut to the persistent state
        let state: &mut SearchbarState = tree.state.downcast_mut();

        // A reference to either the placeholder or the content to render
        let text: &str = if state.content.is_empty() 
            {&self.placeholder} else {&state.content};
        

        let width = bounds.width;
        state.text_max_width = width;

        let _ = state.paragraph.update( Text {
            content: text.into(),
            bounds: Size::new(width, f32::MAX),
            size: self.font_size,
            line_height: self.line_height,
            font: self.font.unwrap_or(Font::DEFAULT),
            wrapping: iced::widget::text::Wrapping::None,
            align_x: iced::widget::text::Alignment::Left,
            align_y: iced::alignment::Vertical::Top,
            hint_factor: None,
            shaping: iced::widget::text::Shaping::Auto
        });

        let glyph_height: f32 = state
            .paragraph
            .raw()
            .line_height()
            .to_absolute(self.font_size)
            .into()
        ;
        
        let height = glyph_height
            + self.padding.top + self.padding.bottom 
            + self.inner_padding.top + self.inner_padding.bottom;

        // println!("Layout is called! The width is {width} and the height is {height}");
        // println!("Layout is called! The text_height is {:?}", state.text_height.get());
        
        Node::new(Size::new(width, height))
    }
    
    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        _cursor: iced::advanced::mouse::Cursor,
        _viewport: &Rectangle,
    )
    {
        // A shortcut to the persistent state
        let state: &SearchbarState = tree.state.downcast_ref();
        
        // The area after the padding is applied
        let size = Size::new(
            layout.bounds().width - self.padding.left - self.padding.right, 
            layout.bounds().height - self.padding.top - self.padding.bottom
        );
        let boundary = Rectangle::new(
            Point::new(
                layout.position().x + self.padding.left, 
                layout.position().y + self.padding.top
            ),
            size
        );

        // == Draw the bar (/background box) == 
        let bar = Quad {
            border: self.border,
            bounds: boundary,
            shadow: self.box_shadow.unwrap_or(Shadow::default()),
            snap: false
        };
        renderer.fill_quad(
            bar, 
            self.bar_color.unwrap_or(theme.palette().background)
        );

        // == Draw the text inside the bar == 
        let text_size = size - self.inner_padding.into();
        let text_origin: Point = Point::new(
            boundary.x + self.inner_padding.left,
            boundary.y + self.inner_padding.top
        );
        let text_bounds = Rectangle::new(text_origin, text_size);

        let mut color = self.text_color.unwrap_or(theme.palette().text);
        if state.content.is_empty() {color.a = 0.65;}

        renderer.fill_paragraph(
            state.paragraph.raw(),
            text_origin,
            color, 
            text_bounds
        );

        match state.cursor_state {
            CursorState::AtCharacter(byte_index) => {
                // Get the grapheme index of the character offset
                let grapheme_index = state.content[0..byte_index]
                    .graphemes(true)
                    .count()
                ;

                // println!("The grapheme index is {grapheme_index}");

                let grapheme_position = state.paragraph
                    .raw()
                    .grapheme_position(0, grapheme_index)
                    .unwrap_or(Point::ORIGIN)
                ;

                // println!("Grapheme position: {grapheme_position}");

                let line_height_px: f32 = self.line_height.to_absolute(self.font_size).into();
                let cursor_height = line_height_px * self.cursor_height_multiplier;
                
                let cursor_height_offset = (line_height_px - cursor_height) / 2.0; 
                
                let cursor = Quad {
                    bounds: Rectangle { 
                        x: text_origin.x + grapheme_position.x - (self.cursor_width / 2.0), 
                        y: text_origin.y + cursor_height_offset,
                        width: self.cursor_width,
                        height: cursor_height
                    },
                    ..Default::default()
                };

                renderer.fill_quad(
                    cursor, 
                    self.cursor_color.unwrap_or(theme.palette().primary)
                );
            }
            CursorState::Selecting(start, end, from_back) => {
                let content: &str = &state.content;
                
                let start_grapheme_position = state.paragraph
                    .raw()
                    .grapheme_position(0, content[0..start].graphemes(true).count())
                    .unwrap_or(Point::ORIGIN);
                
                let end_grapheme_position = state.paragraph
                    .raw()
                    .grapheme_position(0, content[0..end].graphemes(true).count())
                    .unwrap_or(Point::ORIGIN);

                let line_height_px: f32 = self.line_height.to_absolute(self.font_size).into();
                let cursor_height = line_height_px * self.cursor_height_multiplier;
                let cursor_height_offset = (line_height_px - cursor_height) / 2.0; 
                
                let cursor_pos = Point::new(
                    start_grapheme_position.x + text_origin.x - (self.cursor_width / 2.0),
                    text_origin.y + cursor_height_offset
                );

                // Draw selection trail first
                let trail = Quad {
                    bounds: Rectangle {
                        x: cursor_pos.x,
                        y: cursor_pos.y,
                        width: end_grapheme_position.x - start_grapheme_position.x,
                        height: cursor_height
                    },
                    ..Default::default()
                };
                
                renderer.fill_quad(
                    trail,
                    self.cursor_selection_tail_color
                        .unwrap_or(theme.palette().primary.scale_alpha(0.7))
                );

                // Draw the cursor
                let cursor = Quad {
                    bounds: Rectangle { 
                        x: text_origin.x 
                            + if from_back {start_grapheme_position.x} else {end_grapheme_position.x} 
                            - (self.cursor_width / 2.0)
                            , 
                        y: text_origin.y + cursor_height_offset,
                        width: self.cursor_width,
                        height: cursor_height
                    },
                    ..Default::default()
                };

                renderer.fill_quad(
                    cursor, 
                    self.cursor_color.unwrap_or(theme.palette().primary)
                );
            }
        }
    }

    fn update(
        &mut self,
        tree: &mut tree::Tree,
        event: &iced::Event,
        _layout: iced::advanced::Layout<'_>,
        _cursor: iced::advanced::mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, Message>,
        _viewport: &Rectangle,
    )
    {
        // println!("{:#?}", event);
        
        let state: &mut SearchbarState = tree.state.downcast_mut();
        
        if let iced::Event::Keyboard(kyb) = event 
            && let iced::keyboard::Event::KeyPressed { 
                modified_key: key, modifiers: mods,
                key: _,  physical_key: _, location: _, 
                text: _, repeat: _ } = kyb
        {            
            // Imported here to avoid confusion (iced likes to call different 
            // struct the same thing)
            use iced::keyboard::key::Key;
            
            match (key, *mods) {
                // TODO! Close the whole app if esc is spammed
                (Key::Named(Named::Escape), _) => state.escape_pressed(),
                (Key::Named(Named::Space), _) => state.keypress(self, " "),
                (Key::Named(Named::Backspace), _) => state.delete(self, true),
                (Key::Named(Named::Delete), _) => state.delete(self, false),

                // Handle movement
                (Key::Named(Named::ArrowLeft), _) => state.move_cursor(key, mods),
                (Key::Named(Named::ArrowRight), _) => state.move_cursor(key, mods),
                
                //  Handle shortcuts with ctrl
                (Key::Character(key), Modifiers::CTRL) => {
                    match key.as_str() {
                        // Common keycombination to jump to the start of the line
                        "a" => state.cursor_state = CursorState::AtCharacter(0),
                        _ => {}
                    }
                }
                
                (Key::Character(smolstr), _) => state.keypress(self, smolstr),
                _ => {}
            }

            // println!("The cursor is: {:?} editor buffer is: {}", state.cursor_state, state.content);
            shell.request_redraw();
        }
    }
}

impl<Message> From<Searchbar> for Element<'_, Message> {
    fn from(value: Searchbar) -> Self {
        Self::new(value)
    }
}