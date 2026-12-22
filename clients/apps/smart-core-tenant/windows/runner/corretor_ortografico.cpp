#include "corretor_ortografico.h"

#include <flutter/standard_method_codec.h>
#include <objbase.h>
#include <spellcheck.h>
#include <wrl/client.h>

#include <utility>
#include <variant>

using Microsoft::WRL::ComPtr;

namespace {

constexpr wchar_t kIdioma[] = L"pt-BR";
// O menu mostra até 5 correções; e texto com erro demais não precisa de todas.
constexpr int kMaximoDeCorrecoes = 5;
constexpr size_t kMaximoDeErros = 50;

std::wstring ParaUtf16(const std::string& utf8) {
  if (utf8.empty()) {
    return std::wstring();
  }
  const int origem = static_cast<int>(utf8.size());
  const int tamanho =
      ::MultiByteToWideChar(CP_UTF8, 0, utf8.data(), origem, nullptr, 0);
  std::wstring texto(static_cast<size_t>(tamanho), L'\0');
  ::MultiByteToWideChar(CP_UTF8, 0, utf8.data(), origem, texto.data(), tamanho);
  return texto;
}

std::string ParaUtf8(const wchar_t* utf16) {
  const int tamanho = ::WideCharToMultiByte(CP_UTF8, 0, utf16, -1, nullptr, 0,
                                            nullptr, nullptr);
  if (tamanho <= 1) {
    return std::string();
  }
  std::string texto(static_cast<size_t>(tamanho), '\0');
  ::WideCharToMultiByte(CP_UTF8, 0, utf16, -1, texto.data(), tamanho, nullptr,
                        nullptr);
  texto.pop_back();  // O terminador nulo.
  return texto;
}

// Nulo quando o Windows não tem o dicionário pt-BR instalado.
ComPtr<ISpellChecker> CriarCorretor() {
  ComPtr<ISpellCheckerFactory> fabrica;
  if (FAILED(::CoCreateInstance(__uuidof(SpellCheckerFactory), nullptr,
                                CLSCTX_INPROC_SERVER,
                                IID_PPV_ARGS(&fabrica)))) {
    return nullptr;
  }
  BOOL suportado = FALSE;
  if (FAILED(fabrica->IsSupported(kIdioma, &suportado)) || !suportado) {
    return nullptr;
  }
  ComPtr<ISpellChecker> corretor;
  if (FAILED(fabrica->CreateSpellChecker(kIdioma, &corretor))) {
    return nullptr;
  }
  return corretor;
}

flutter::EncodableValue ListarErros(ISpellChecker* corretor,
                                    const std::wstring& texto) {
  ComPtr<IEnumSpellingError> erros;
  if (FAILED(corretor->Check(texto.c_str(), &erros))) {
    return flutter::EncodableValue();
  }
  flutter::EncodableList lista;
  ComPtr<ISpellingError> erro;
  while (lista.size() < kMaximoDeErros &&
         erros->Next(erro.ReleaseAndGetAddressOf()) == S_OK) {
    ULONG inicio = 0;
    ULONG tamanho = 0;
    if (FAILED(erro->get_StartIndex(&inicio)) ||
        FAILED(erro->get_Length(&tamanho)) || tamanho == 0 ||
        inicio + tamanho > texto.size()) {
      continue;
    }
    flutter::EncodableList item{
        flutter::EncodableValue(static_cast<int32_t>(inicio)),
        flutter::EncodableValue(static_cast<int32_t>(inicio + tamanho))};
    const std::wstring palavra = texto.substr(inicio, tamanho);
    ComPtr<IEnumString> correcoes;
    if (SUCCEEDED(corretor->Suggest(palavra.c_str(), &correcoes))) {
      LPOLESTR correcao = nullptr;
      for (int i = 0; i < kMaximoDeCorrecoes &&
                      correcoes->Next(1, &correcao, nullptr) == S_OK;
           ++i) {
        item.push_back(flutter::EncodableValue(ParaUtf8(correcao)));
        ::CoTaskMemFree(correcao);
      }
    }
    lista.push_back(flutter::EncodableValue(std::move(item)));
  }
  return flutter::EncodableValue(std::move(lista));
}

}  // namespace

CorretorOrtografico::CorretorOrtografico(HWND janela,
                                         flutter::BinaryMessenger* mensageiro)
    : janela_(janela),
      canal_(std::make_unique<flutter::MethodChannel<Valor>>(
          mensageiro, "smartcore/ortografia",
          &flutter::StandardMethodCodec::GetInstance())) {
  canal_->SetMethodCallHandler(
      [this](const flutter::MethodCall<Valor>& chamada, Resposta resultado) {
        const auto* texto =
            chamada.arguments()
                ? std::get_if<std::string>(chamada.arguments())
                : nullptr;
        if (chamada.method_name() != "verificar" || texto == nullptr) {
          resultado->NotImplemented();
          return;
        }
        Verificar(ParaUtf16(*texto), std::move(resultado));
      });
}

CorretorOrtografico::~CorretorOrtografico() {
  canal_->SetMethodCallHandler(nullptr);
  {
    std::lock_guard<std::mutex> guarda(trava_);
    encerrar_ = true;
  }
  aviso_.notify_one();
  if (trabalhador_.joinable()) {
    trabalhador_.join();
  }
  if (esperando_) {
    esperando_->Success();
  }
}

void CorretorOrtografico::Verificar(std::wstring texto, Resposta resposta) {
  // Só o texto mais novo interessa: o pedido anterior volta como cancelado.
  if (esperando_) {
    esperando_->Success();
  }
  esperando_ = std::move(resposta);
  ++numero_esperado_;
  {
    std::lock_guard<std::mutex> guarda(trava_);
    texto_ = std::move(texto);
    numero_pedido_ = numero_esperado_;
    ha_pedido_ = true;
  }
  // A thread só nasce no primeiro uso: quem não abre uma conversa não a paga.
  if (!trabalhador_.joinable()) {
    trabalhador_ = std::thread(&CorretorOrtografico::Trabalhar, this);
  }
  aviso_.notify_one();
}

void CorretorOrtografico::Entregar() {
  Valor resultado;
  {
    std::lock_guard<std::mutex> guarda(trava_);
    if (!esperando_ || numero_resultado_ != numero_esperado_) {
      return;
    }
    resultado = std::move(resultado_);
    resultado_ = Valor();
  }
  Resposta resposta = std::move(esperando_);
  resposta->Success(resultado);
}

void CorretorOrtografico::Trabalhar() {
  const bool com = SUCCEEDED(::CoInitializeEx(nullptr, COINIT_MULTITHREADED));
  {
    ComPtr<ISpellChecker> corretor = com ? CriarCorretor() : nullptr;
    while (true) {
      std::wstring texto;
      unsigned numero = 0;
      {
        std::unique_lock<std::mutex> guarda(trava_);
        aviso_.wait(guarda, [this] { return ha_pedido_ || encerrar_; });
        if (encerrar_) {
          break;
        }
        texto = std::move(texto_);
        texto_.clear();
        numero = numero_pedido_;
        ha_pedido_ = false;
      }
      Valor resultado = corretor ? ListarErros(corretor.Get(), texto) : Valor();
      {
        std::lock_guard<std::mutex> guarda(trava_);
        resultado_ = std::move(resultado);
        numero_resultado_ = numero;
      }
      ::PostMessageW(janela_, kMensagemOrtografia, 0, 0);
    }
  }
  if (com) {
    ::CoUninitialize();
  }
}
