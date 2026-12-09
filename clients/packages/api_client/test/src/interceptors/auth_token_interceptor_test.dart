import 'package:api_client/src/interceptors/auth_token_interceptor.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:grpc/grpc.dart';
import 'package:mocktail/mocktail.dart';

class MockClientMethod<Q, R> extends Mock implements ClientMethod<Q, R> {}

class MockClientUnaryInvoker<Q, R> extends Mock {
  ResponseFuture<R> call(
    ClientMethod<Q, R> method,
    Q request,
    CallOptions options,
  );
}

class FakeResponseFuture<R> extends Mock implements ResponseFuture<R> {}

class MockInvokerStreaming extends Mock {
  ResponseStream<R> call<Q, R>(
    ClientMethod<Q, R> method,
    Stream<Q> requests,
    CallOptions options,
  );
}

class FakeResponseStream<R> extends Mock implements ResponseStream<R> {}

void main() {
  setUpAll(() {
    registerFallbackValue(CallOptions());
    registerFallbackValue(MockClientMethod<String, String>());
    registerFallbackValue(Stream<String>.empty());
  });

  group('AuthTokenInterceptor', () {
    late MockClientMethod<String, String> mockMethod;
    late MockClientUnaryInvoker<String, String> mockInvoker;
    late FakeResponseFuture<String> fakeResponse;

    setUp(() {
      mockMethod = MockClientMethod<String, String>();
      mockInvoker = MockClientUnaryInvoker<String, String>();
      fakeResponse = FakeResponseFuture<String>();

      when(() => mockMethod.path).thenReturn(
        '/smartcore.contracts.queries.AdminService/ListAtendimentos',
      );
      when(
        () => mockInvoker.call(any(), any(), any()),
      ).thenAnswer((_) => fakeResponse);
    });

    test('injeta access token quando presente e não vazio', () async {
      final interceptor = AuthTokenInterceptor(() async => 'meu_token_123');

      interceptor.interceptUnary<String, String>(
        mockMethod,
        'requisicao',
        CallOptions(),
        mockInvoker.call,
      );

      final captured =
          verify(
                () => mockInvoker.call(mockMethod, 'requisicao', captureAny()),
              ).captured.single
              as CallOptions;

      final metadata = <String, String>{};
      for (final provider in captured.metadataProviders) {
        await provider(metadata, 'some_uri');
      }

      expect(metadata['authorization'], 'Bearer meu_token_123');
    });

    test('não injeta access token quando nulo', () async {
      final interceptor = AuthTokenInterceptor(() async => null);

      interceptor.interceptUnary<String, String>(
        mockMethod,
        'requisicao',
        CallOptions(),
        mockInvoker.call,
      );

      final captured =
          verify(
                () => mockInvoker.call(mockMethod, 'requisicao', captureAny()),
              ).captured.single
              as CallOptions;

      final metadata = <String, String>{};
      for (final provider in captured.metadataProviders) {
        await provider(metadata, 'some_uri');
      }

      expect(metadata.containsKey('authorization'), isFalse);
    });

    test('não injeta access token quando vazio', () async {
      final interceptor = AuthTokenInterceptor(() async => '');

      interceptor.interceptUnary<String, String>(
        mockMethod,
        'requisicao',
        CallOptions(),
        mockInvoker.call,
      );

      final captured =
          verify(
                () => mockInvoker.call(mockMethod, 'requisicao', captureAny()),
              ).captured.single
              as CallOptions;

      final metadata = <String, String>{};
      for (final provider in captured.metadataProviders) {
        await provider(metadata, 'some_uri');
      }

      expect(metadata.containsKey('authorization'), isFalse);
    });

    test('interceptStreaming também injeta o access token', () async {
      // Sem o token o servidor recusa o StreamAtendimentos, e o quadro fica
      // sem tempo real.
      final interceptor = AuthTokenInterceptor(() async => 'token_do_stream');
      final mockRequests = Stream<String>.value('req');
      final mockInvokerStreaming = MockInvokerStreaming();

      when(
        () => mockInvokerStreaming.call<String, String>(any(), any(), any()),
      ).thenAnswer((_) => FakeResponseStream<String>());

      interceptor.interceptStreaming<String, String>(
        mockMethod,
        mockRequests,
        CallOptions(),
        mockInvokerStreaming.call,
      );

      final captured =
          verify(
                () => mockInvokerStreaming.call<String, String>(
                  mockMethod,
                  mockRequests,
                  captureAny(),
                ),
              ).captured.single
              as CallOptions;

      final metadata = <String, String>{};
      for (final provider in captured.metadataProviders) {
        await provider(metadata, 'some_uri');
      }

      expect(metadata['authorization'], 'Bearer token_do_stream');
    });

    test('Refresh não consulta o token: pedir o token renovaria e travaria o '
        'próprio refresh', () async {
      // Regressão: o provider chamava o `AuthService`, que renovava porque o
      // access estava vencendo, e o refresh esperava a si mesmo até o prazo.
      var consultas = 0;
      final interceptor = AuthTokenInterceptor(() async {
        consultas++;
        return 'token_vencendo';
      });
      when(
        () => mockMethod.path,
      ).thenReturn('/smartcore.contracts.queries.AuthService/Refresh');

      interceptor.interceptUnary<String, String>(
        mockMethod,
        'requisicao',
        CallOptions(),
        mockInvoker.call,
      );

      final captured =
          verify(
                () => mockInvoker.call(mockMethod, 'requisicao', captureAny()),
              ).captured.single
              as CallOptions;

      final metadata = <String, String>{};
      for (final provider in captured.metadataProviders) {
        await provider(metadata, 'some_uri');
      }

      expect(consultas, 0);
      expect(metadata.containsKey('authorization'), isFalse);
    });

    test('Login também sai sem consultar o token', () async {
      var consultas = 0;
      final interceptor = AuthTokenInterceptor(() async {
        consultas++;
        return 'qualquer';
      });
      when(
        () => mockMethod.path,
      ).thenReturn('/smartcore.contracts.queries.AuthService/Login');

      interceptor.interceptUnary<String, String>(
        mockMethod,
        'requisicao',
        CallOptions(),
        mockInvoker.call,
      );

      final captured =
          verify(
                () => mockInvoker.call(mockMethod, 'requisicao', captureAny()),
              ).captured.single
              as CallOptions;
      for (final provider in captured.metadataProviders) {
        await provider(<String, String>{}, 'some_uri');
      }

      expect(consultas, 0);
    });

    test(
      'Logout continua levando o token (o servidor bloqueia o access)',
      () async {
        final interceptor = AuthTokenInterceptor(() async => 'token_atual');
        when(
          () => mockMethod.path,
        ).thenReturn('/smartcore.contracts.queries.AuthService/Logout');

        interceptor.interceptUnary<String, String>(
          mockMethod,
          'requisicao',
          CallOptions(),
          mockInvoker.call,
        );

        final captured =
            verify(
                  () =>
                      mockInvoker.call(mockMethod, 'requisicao', captureAny()),
                ).captured.single
                as CallOptions;
        final metadata = <String, String>{};
        for (final provider in captured.metadataProviders) {
          await provider(metadata, 'some_uri');
        }

        expect(metadata['authorization'], 'Bearer token_atual');
      },
    );
  });
}
