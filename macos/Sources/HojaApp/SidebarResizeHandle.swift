import AppKit

// ---------------------------------------------------------------------------
// Rex-style Invisible Drag Seam for Resizing Sidebar Width
// ---------------------------------------------------------------------------

final class SidebarResizeHandleView: NSView {
    var onDragBegan: (() -> Void)?
    var onDragDeltaX: ((CGFloat) -> Void)?
    var onDragEnded: (() -> Void)?
    var onDoubleClickReset: (() -> Void)?

    private var isHovered = false
    private var isDragging = false
    private var dragStartScreenX: CGFloat = 0
    private var trackingArea: NSTrackingArea?
    private let indicatorLayer = CALayer()

    var darkMode: Bool = false {
        didSet { updateIndicatorColor() }
    }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.backgroundColor = NSColor.clear.cgColor
        indicatorLayer.opacity = 0.0
        layer?.addSublayer(indicatorLayer)
        updateIndicatorColor()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override var mouseDownCanMoveWindow: Bool { false }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let pad: CGFloat = 6
        let lineH = max(0, bounds.height - pad * 2)
        indicatorLayer.frame = CGRect(x: floor(bounds.width * 0.5) - 0.5, y: pad, width: 1.5, height: lineH)
        indicatorLayer.cornerRadius = 0.75
        CATransaction.commit()
    }

    private func updateIndicatorColor() {
        let color = isDragging
            ? NSColor(red: 0.96, green: 0.45, blue: 0.16, alpha: 0.85)
            : (darkMode ? NSColor.white.withAlphaComponent(0.28) : NSColor.black.withAlphaComponent(0.22))
        indicatorLayer.backgroundColor = color.cgColor
        indicatorLayer.opacity = (isHovered || isDragging) ? 1.0 : 0.0
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let ta = trackingArea { removeTrackingArea(ta) }
        let ta = NSTrackingArea(
            rect: bounds,
            options: [.mouseEnteredAndExited, .cursorUpdate, .activeInKeyWindow, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(ta)
        trackingArea = ta
    }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: .resizeLeftRight)
    }

    override func cursorUpdate(with event: NSEvent) {
        NSCursor.resizeLeftRight.set()
    }

    override func mouseEntered(with event: NSEvent) {
        isHovered = true
        updateIndicatorColor()
        NSCursor.resizeLeftRight.set()
    }

    override func mouseExited(with event: NSEvent) {
        isHovered = false
        if !isDragging {
            updateIndicatorColor()
            NSCursor.arrow.set()
        }
    }

    override func mouseDown(with event: NSEvent) {
        if event.clickCount == 2 {
            onDoubleClickReset?()
            return
        }
        isDragging = true
        dragStartScreenX = NSEvent.mouseLocation.x
        updateIndicatorColor()
        NSCursor.resizeLeftRight.push()
        onDragBegan?()
    }

    override func mouseDragged(with event: NSEvent) {
        guard isDragging else { return }
        let dx = NSEvent.mouseLocation.x - dragStartScreenX
        onDragDeltaX?(dx)
    }

    override func mouseUp(with event: NSEvent) {
        guard isDragging else { return }
        isDragging = false
        NSCursor.pop()
        updateIndicatorColor()
        onDragEnded?()
    }
}
