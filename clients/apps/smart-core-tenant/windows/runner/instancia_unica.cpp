#include "instancia_unica.h"

#include <stdint.h>
#include <string.h>
#include <wchar.h>

#include <cstdio>

namespace {

// Classe da janela do runner (win32_window.cpp). É a mesma em todo app
// Flutter: por isso a busca também confere título e caminho do processo.
constexpr wchar_t kClasseDaJanela[] = L"FLUTTER_RUNNER_WIN32_WINDOW";

// Hooks do Velopack que rodam e encerram o processo. O Velopack compara o
// primeiro argumento em minúsculas; aqui a comparação também ignora a caixa.
constexpr const char* kHooksDoVelopack[] = {
    "--veloapp-install",
    "--veloapp-updated",
    "--veloapp-obsolete",
    "--veloapp-uninstall",
};

// Tentativas de achar a janela da 1ª instância (ela pode estar subindo ou,
// depois do "Sair", terminando de encerrar o engine).
constexpr int kTentativas = 25;
constexpr DWORD kIntervaloMs = 200;

std::wstring CaminhoDoExe() {
  std::wstring caminho(32768, L'\0');
  const DWORD tamanho = ::GetModuleFileNameW(
      nullptr, caminho.data(), static_cast<DWORD>(caminho.size()));
  caminho.resize(tamanho);
  return caminho;
}

// FNV-1a de 64 bits do caminho em minúsculas: o nome do mutex não leva o
// caminho em claro (que tem o nome do usuário do Windows).
uint64_t HashDoCaminho(std::wstring caminho) {
  if (!caminho.empty()) {
    ::CharLowerBuffW(caminho.data(), static_cast<DWORD>(caminho.size()));
  }
  uint64_t hash = 14695981039346656037ULL;
  for (wchar_t c : caminho) {
    hash ^= static_cast<uint64_t>(c);
    hash *= 1099511628211ULL;
  }
  return hash;
}

struct Busca {
  const std::wstring* caminho;
  HWND encontrada;
};

bool MesmoExecutavel(DWORD pid, const std::wstring& caminho) {
  HANDLE processo =
      ::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
  if (!processo) {
    return false;
  }
  std::wstring outro(32768, L'\0');
  DWORD tamanho = static_cast<DWORD>(outro.size());
  const bool ok =
      ::QueryFullProcessImageNameW(processo, 0, outro.data(), &tamanho) != 0;
  ::CloseHandle(processo);
  if (!ok) {
    return false;
  }
  outro.resize(tamanho);
  return _wcsicmp(outro.c_str(), caminho.c_str()) == 0;
}

BOOL CALLBACK ConferirJanela(HWND janela, LPARAM parametro) {
  auto* busca = reinterpret_cast<Busca*>(parametro);
  wchar_t classe[64] = {};
  ::GetClassNameW(janela, classe, 64);
  if (wcscmp(classe, kClasseDaJanela) != 0) {
    return TRUE;
  }
  wchar_t titulo[128] = {};
  ::GetWindowTextW(janela, titulo, 128);
  if (wcscmp(titulo, kTituloDaJanela) != 0) {
    return TRUE;
  }
  DWORD pid = 0;
  ::GetWindowThreadProcessId(janela, &pid);
  if (pid == 0 || pid == ::GetCurrentProcessId() ||
      !MesmoExecutavel(pid, *busca->caminho)) {
    return TRUE;
  }
  busca->encontrada = janela;
  return FALSE;
}

HWND JanelaDaOutraInstancia(const std::wstring& caminho) {
  Busca busca{&caminho, nullptr};
  ::EnumWindows(ConferirJanela, reinterpret_cast<LPARAM>(&busca));
  return busca.encontrada;
}

}  // namespace

UINT MensagemMostrarJanela() {
  static const UINT mensagem =
      ::RegisterWindowMessageW(L"SmartCoreTenant.MostrarJanela");
  return mensagem;
}

bool EhHookDoVelopack(const std::vector<std::string>& argumentos) {
  if (argumentos.empty()) {
    return false;
  }
  for (const char* hook : kHooksDoVelopack) {
    if (_stricmp(argumentos.front().c_str(), hook) == 0) {
      return true;
    }
  }
  return false;
}

InstanciaUnica::~InstanciaUnica() {
  if (mutex_) {
    ::CloseHandle(mutex_);
  }
}

bool InstanciaUnica::Adquirir() {
  const std::wstring caminho = CaminhoDoExe();
  wchar_t nome[96] = {};
  swprintf_s(nome, L"Local\\SmartCoreTenant.InstanciaUnica.%016llx",
             static_cast<unsigned long long>(HashDoCaminho(caminho)));

  for (int i = 0; i < kTentativas; ++i) {
    mutex_ = ::CreateMutexW(nullptr, FALSE, nome);
    if (!mutex_) {
      // Sem mutex não há como coordenar: abrir é melhor que não abrir.
      ::OutputDebugStringW(L"instancia_unica: CreateMutexW falhou\n");
      return true;
    }
    if (::GetLastError() != ERROR_ALREADY_EXISTS) {
      return true;
    }

    // Já existe uma instância: ela mostra a janela; esta encerra.
    if (HWND janela = JanelaDaOutraInstancia(caminho)) {
      DWORD pid = 0;
      ::GetWindowThreadProcessId(janela, &pid);
      // Esta instância acabou de ser aberta pela pessoa e tem o direito de
      // primeiro plano: repassa para a outra trazer a janela para a frente.
      ::AllowSetForegroundWindow(pid);
      ::PostMessageW(janela, MensagemMostrarJanela(), 0, 0);
      ::CloseHandle(mutex_);
      mutex_ = nullptr;
      return false;
    }

    // Mutex sem janela: a outra ainda está subindo ou acabou de receber o
    // "Sair" e está encerrando. Solta o handle e tenta de novo — quando ela
    // sair, o mutex some e esta vira a primeira.
    ::CloseHandle(mutex_);
    mutex_ = nullptr;
    ::Sleep(kIntervaloMs);
  }

  // A outra continua viva sem janela (travada): encerra do mesmo jeito —
  // nunca dois processos da mesma instalação.
  ::OutputDebugStringW(
      L"instancia_unica: janela da outra instancia nao encontrada\n");
  return false;
}
