// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.annotation.SuppressLint
import android.graphics.Insets
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceView
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.FrameLayout
import de.wg.amsel.Call.Stage
import kotlin.math.hypot
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Where the two pictures lie, and what moves with them. In a talk one is small: a tap exchanges the
 * two, and the small one goes into any corner by dragging or with the arrow keys.
 */
class Pictures(private val activity: MainActivity) {
    private val root: View = activity.findViewById(R.id.root)
    private val own: SurfaceView = activity.findViewById(R.id.own)
    private val other: SurfaceView = activity.findViewById(R.id.other)
    private val turn: View = activity.findViewById(R.id.turn)
    private val sign: View = activity.findViewById(R.id.muted_sign)
    private val stack: View = activity.findViewById(R.id.stack)
    private val peek: View = activity.findViewById(R.id.peek)
    private val theirs: View = activity.findViewById(R.id.theirs)
    private val live: View = activity.findViewById(R.id.live)
    private var swapped = false
    private var top = false
    private var left = false

    /** The system bars and cutouts. */
    var bars: Insets = Insets.NONE

    private val small get() = if (swapped) other else own

    init {
        own.setZOrderMediaOverlay(true)
        drag(own)
        drag(other)
        turn.setOnClickListener { Call.flip() }
        stack.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> root.post { place() } }
    }

    /** The own picture is the small one again. */
    fun reset() {
        if (swapped) swap()
    }

    private fun swap() {
        swapped = !swapped
        // Takes effect with the new layout; both surfaces stay as they are.
        own.setZOrderMediaOverlay(!swapped)
        other.setZOrderMediaOverlay(swapped)
        place()
        Call.seen("swapped\t$swapped")
    }

    private fun move(upper: Boolean, leftmost: Boolean) {
        top = upper
        left = leftmost
        place()
        Call.seen("corner\t" + (if (top) "t" else "b") + (if (left) "l" else "r"))
    }

    // Lint does not see that the listener calls performClick in a lambda of its own.
    @SuppressLint("ClickableViewAccessibility")
    private fun drag(view: View) {
        val slop = ViewConfiguration.get(activity).scaledTouchSlop
        var x = 0f
        var y = 0f
        var dragging = false
        view.setOnClickListener {
            // A first tap only brings the buttons back.
            if (stack.visibility != View.VISIBLE) activity.showButtons(true) else swap()
        }
        view.setOnTouchListener { _, event ->
            if (view !== small || Call.stage != Stage.TALKING) return@setOnTouchListener false
            val across = event.rawX - x
            val along = event.rawY - y
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    x = event.rawX
                    y = event.rawY
                    dragging = false
                }
                MotionEvent.ACTION_MOVE -> {
                    dragging = dragging || hypot(across, along) > slop
                    if (dragging) shift(view, across, along)
                }
                MotionEvent.ACTION_UP -> {
                    if (dragging) {
                        val upper = view.y + view.height / 2 < root.height / 2
                        val leftmost = view.x + view.width / 2 < root.width / 2
                        shift(view, 0f, 0f)
                        move(upper, leftmost)
                    } else {
                        view.performClick()
                    }
                }
                MotionEvent.ACTION_CANCEL -> shift(view, 0f, 0f)
            }
            true
        }
        view.setOnKeyListener { _, code, event ->
            if (view !== small || event.action != KeyEvent.ACTION_DOWN) return@setOnKeyListener false
            when (code) {
                KeyEvent.KEYCODE_DPAD_UP -> move(true, left)
                KeyEvent.KEYCODE_DPAD_DOWN -> move(false, left)
                KeyEvent.KEYCODE_DPAD_LEFT -> move(top, true)
                KeyEvent.KEYCODE_DPAD_RIGHT -> move(top, false)
                else -> return@setOnKeyListener false
            }
            true
        }
    }

    /** The button on the own picture goes with it. */
    private fun shift(view: View, across: Float, along: Float) {
        view.translationX = across
        view.translationY = along
        if (view === own) {
            turn.translationX = across
            turn.translationY = along
        }
    }

    private fun dp(value: Int) = (value * activity.resources.displayMetrics.density).toInt()

    /** The own picture is large until the talk begins; the other one keeps its shape. */
    fun place() {
        val (width, height) = root.width to root.height
        if (width == 0) return
        val talking = Call.stage == Stage.TALKING
        val rtl = root.layoutDirection == View.LAYOUT_DIRECTION_RTL
        fun side(leftmost: Boolean) = if (leftmost != rtl) Gravity.START else Gravity.END
        fun edge(leftmost: Boolean) = if (leftmost) bars.left else bars.right
        val buttons = stack.visibility == View.VISIBLE
        val corner = (if (top) Gravity.TOP else Gravity.BOTTOM) or side(left)
        val beside = edge(left) + dp(14)
        val above = when {
            top -> bars.top + dp(if (buttons) 72 else 16)
            buttons -> stack.height + dp(14)
            else -> bars.bottom + dp(16)
        }
        val short = (min(width, height) * 0.28f).toInt()
        val upright = height >= width
        var ownWidth = short
        var ownHeight = short * 16 / 9
        if (!upright) ownWidth = ownHeight.also { ownHeight = ownWidth }

        if (talking && !swapped) {
            put(own, ownWidth, ownHeight, corner, beside, above)
            limit(own, ownWidth, ownHeight)
        } else {
            put(own, width, height, Gravity.CENTER, 0, 0)
            limit(own, width, height)
        }

        if (Call.width > 0) {
            if (talking && swapped) {
                val scale = short.toFloat() / min(Call.width, Call.height)
                put(other, (Call.width * scale).toInt(), (Call.height * scale).toInt(), corner, beside, above)
            } else {
                // Fills the screen if both have the same direction, and is whole if they do not.
                val across = width.toFloat() / Call.width
                val along = height.toFloat() / Call.height
                val same = (width > height) == (Call.width > Call.height)
                val scale = if (same) maxOf(across, along) else min(across, along)
                put(other, (Call.width * scale).toInt(), (Call.height * scale).toInt(), Gravity.CENTER, 0, 0)
            }
        }
        tap(own, talking && !swapped, R.string.own_picture)
        tap(other, talking && swapped, R.string.other_picture)

        // It goes with the other buttons, as on the guest page.
        val turns = talking && buttons && Call.camera && Call.cameras.size > 1
        turn.visibility = if (turns) View.VISIBLE else View.GONE
        when {
            swapped -> put(turn, dp(48), dp(48), Gravity.TOP or side(false), edge(false) + dp(16), bars.top + dp(16))
            else -> {
                // The bottom right corner of the own picture.
                val x = if (left) beside + ownWidth - dp(52) else beside + dp(4)
                val y = if (top) above + ownHeight - dp(52) else above + dp(4)
                put(turn, dp(48), dp(48), corner, x, y)
            }
        }

        // The hint about the buttons stays clear of a small picture at the top.
        val hint = (if (top) Gravity.BOTTOM else Gravity.TOP) or Gravity.CENTER_HORIZONTAL
        put(peek, WRAP_CONTENT, WRAP_CONTENT, hint, 0, if (top) bars.bottom + dp(72) else bars.top + dp(20))

        // Below the check code and the time, below a small picture up there and below the values.
        var under = if (talking && top) above + ownHeight + dp(8) else bars.top + dp(64)
        if (live.visibility == View.VISIBLE) under = maxOf(under, live.bottom + dp(8))
        put(theirs, WRAP_CONTENT, WRAP_CONTENT, Gravity.TOP or Gravity.CENTER_HORIZONTAL, 0, under)

        val muted = talking && !buttons && !Call.microphone
        sign.visibility = if (muted) View.VISIBLE else View.GONE
        // Out of the way of the small picture.
        val taken = !top && left && (swapped || Call.camera)
        put(sign, dp(40), dp(40), Gravity.BOTTOM or side(!taken), edge(!taken) + dp(18), bars.bottom + dp(16))
    }

    /**
     * No more pixels behind the own picture than the camera delivers (sending.rs), in the shape of
     * the view; the display makes it as large as the view. At the size of a phone's screen each of
     * the surface's buffers would take several times the memory, for no sharper picture.
     */
    private fun limit(view: SurfaceView, width: Int, height: Int) {
        val scale = minOf(1f, CAMERA_LONG / maxOf(width, height), CAMERA_SHORT / min(width, height))
        view.holder.setFixedSize((width * scale).roundToInt(), (height * scale).roundToInt())
    }

    /** Only the small picture takes taps and the keyboard. */
    private fun tap(view: View, small: Boolean, name: Int) {
        view.isClickable = small
        view.isFocusable = small
        view.contentDescription = if (small) activity.getText(name) else null
    }

    /** `side` and `end` are the distances to the edges named by the gravity. */
    private fun put(view: View, width: Int, height: Int, gravity: Int, side: Int, end: Int) {
        val old = view.layoutParams as FrameLayout.LayoutParams
        val wanted = FrameLayout.LayoutParams(width, height, gravity)
        if (gravity != Gravity.CENTER) {
            if (gravity and Gravity.RELATIVE_HORIZONTAL_GRAVITY_MASK == Gravity.START) wanted.marginStart = side
            else wanted.marginEnd = side
            if (gravity and Gravity.VERTICAL_GRAVITY_MASK == Gravity.TOP) wanted.topMargin = end
            else wanted.bottomMargin = end
        }
        val same = old.width == width && old.height == height && old.gravity == gravity &&
            old.marginStart == wanted.marginStart && old.marginEnd == wanted.marginEnd &&
            old.topMargin == wanted.topMargin && old.bottomMargin == wanted.bottomMargin
        if (!same) view.layoutParams = wanted
    }

    private companion object {
        const val CAMERA_LONG = 1280f
        const val CAMERA_SHORT = 720f
    }
}
