package com.console.mobile.feature.onboarding

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.console.mobile.AppContainer
import com.console.mobile.data.account.AccountException
import com.console.mobile.ui.components.common.new.ActionButton
import com.console.mobile.ui.components.common.new.ActionButtonKind
import com.console.mobile.ui.components.common.new.TextInput
import com.console.mobile.ui.theme.NewTheme
import kotlinx.coroutines.launch

/**
 * The first screen: sign in to a Console account, or create one. A signed-in
 * account brings its servers with it, so there is no host or pairing code to type.
 */
@Composable
fun LoginScreen() {
    val scope = rememberCoroutineScope()
    var creating by remember { mutableStateOf(false) }
    var name by remember { mutableStateOf("") }
    var email by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    val minPassword = if (creating) 8 else 1
    val ready = email.isNotBlank() && password.length >= minPassword && (!creating || name.isNotBlank())

    fun submit() {
        if (busy || !ready) return
        busy = true
        error = null
        scope.launch {
            try {
                if (creating) {
                    AppContainer.accountRepository.signUp(email.trim(), password, name.trim())
                } else {
                    AppContainer.accountRepository.signIn(email.trim(), password)
                }
                runCatching { AppContainer.accountSync.sync() }
            } catch (e: AccountException) {
                error = e.message
            } catch (e: java.io.IOException) {
                error = "Could not reach Console. Check your connection and try again."
            } catch (e: Exception) {
                error = e.message ?: "Something went wrong."
            } finally {
                busy = false
            }
        }
    }

    Column(
        modifier =
            Modifier
                .fillMaxSize()
                .background(NewTheme.Background)
                .statusBarsPadding()
                .navigationBarsPadding()
                .imePadding(),
    ) {
        Column(
            modifier =
                Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text("Console", color = NewTheme.TextPrimary, fontSize = 32.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
            Text(
                if (creating) "Create your account" else "Sign in to see your servers",
                color = NewTheme.TextSecondary,
                fontSize = 15.sp,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 8.dp, bottom = 28.dp),
            )
            Column(modifier = Modifier.fillMaxWidth(), horizontalAlignment = Alignment.Start) {
                if (creating) {
                    TextInput("Name", name, { name = it }, "How should we call you?")
                    Box(Modifier.padding(top = 12.dp))
                }
                TextInput("Email", email, { email = it.trim() }, "you@example.com", keyboardType = KeyboardType.Email)
                Box(Modifier.padding(top = 12.dp))
                TextInput(
                    "Password",
                    password,
                    { password = it },
                    if (creating) "At least 8 characters" else "Your password",
                    secret = true,
                )
            }
            error?.let {
                Text(it, color = NewTheme.Danger, fontSize = 13.sp, modifier = Modifier.fillMaxWidth().padding(top = 12.dp, start = 4.dp))
            }
            ActionButton(
                text = if (creating) "Create account" else "Sign in",
                onClick = ::submit,
                kind = ActionButtonKind.Primary,
                enabled = ready,
                loading = busy,
                modifier = Modifier.fillMaxWidth().padding(top = 20.dp),
            )
        }
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .clickable(enabled = !busy) {
                        creating = !creating
                        error = null
                    }.padding(vertical = 20.dp),
            horizontalArrangement = Arrangement.Center,
        ) {
            Text(
                if (creating) "Already have an account? " else "Don't have an account? ",
                color = NewTheme.TextSecondary,
                fontSize = 14.sp,
            )
            Text(
                if (creating) "Sign in" else "Sign up",
                color = NewTheme.TextPrimary,
                fontSize = 14.sp,
                fontWeight = FontWeight.SemiBold,
            )
        }
    }
}

/** Signed in, but the account has no servers yet. */
@Composable
fun NoServersScreen() {
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(true) }
    var message by remember { mutableStateOf<String?>(null) }
    var settled by remember { mutableStateOf(false) }
    val profile = AppContainer.accountRepository.profile

    // Signing in swaps the login screen out, which cancels anything it started, so
    // the first load of the account's servers happens here. Until it settles we
    // show a loading state: painting "No servers yet" first and swapping to Home
    // a second later read as a broken refresh to the user.
    LaunchedEffect(Unit) {
        val result = runCatching { AppContainer.accountSync.sync() }
        settled = true
        busy = false
        result.exceptionOrNull()?.let { message = it.message ?: "Could not load your servers." }
    }

    Column(
        modifier =
            Modifier
                .fillMaxSize()
                .background(NewTheme.Background)
                .statusBarsPadding()
                .navigationBarsPadding()
                .padding(horizontal = 16.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        if (!settled) {
            CircularProgressIndicator(color = NewTheme.TextSecondary)
            Text("Loading your servers…", color = NewTheme.TextSecondary, fontSize = 15.sp, textAlign = TextAlign.Center, modifier = Modifier.padding(top = 16.dp))
        } else {
            Text("No servers yet", color = NewTheme.TextPrimary, fontSize = 26.sp, fontWeight = FontWeight.Bold)
        }
        Text(
            "On the machine you want to use, run  console login  and approve it from this app.",
            color = NewTheme.TextSecondary,
            fontSize = 15.sp,
            textAlign = TextAlign.Center,
            modifier = Modifier.padding(top = 8.dp, bottom = 8.dp),
        )
        profile?.let { Text("Signed in as ${it.email}", color = NewTheme.TextMuted, fontSize = 13.sp) }
        message?.let { Text(it, color = NewTheme.Danger, fontSize = 13.sp, modifier = Modifier.padding(top = 8.dp)) }
        ActionButton(
            text = "Refresh",
            enabled = settled,
            onClick = {
                busy = true
                message = null
                scope.launch {
                    message =
                        try {
                            if (AppContainer.accountSync.sync() == 0) "Nothing yet." else null
                        } catch (e: Exception) {
                            e.message ?: "Could not refresh."
                        }
                    busy = false
                }
            },
            kind = ActionButtonKind.Primary,
            loading = busy,
            modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
        )
        ActionButton(
            text = "Sign out",
            onClick = { scope.launch { AppContainer.accountRepository.signOut() } },
            modifier = Modifier.fillMaxWidth().padding(top = 12.dp),
        )
    }
}
